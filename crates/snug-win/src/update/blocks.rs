use super::{BlockDownload, HttpClient, sha256_hex};
use serde::Deserialize;
use std::{collections::HashMap, path::Path};

const BLOCK: usize = 64 * 1024;
const MAX_EXE: usize = 12 * 1024 * 1024;

#[derive(Deserialize)]
struct Manifest {
    size: usize,
    blocks: Vec<String>,
    #[serde(default)]
    prefixes: Vec<String>,
}

// Linker changes can shift an embedded resource by only a few bytes. Use short
// release-provided prefixes to locate candidates, then prove each with SHA-256.
fn match_shifted<'a>(old: &'a [u8], manifest: &Manifest, reusable: &mut [Option<&'a [u8]>]) {
    let mut candidates: HashMap<[u8; 16], Vec<usize>> = HashMap::new();
    for (i, prefix) in manifest.prefixes.iter().enumerate() {
        if i >= reusable.len() || reusable[i].is_some() || prefix.len() != 32 || !prefix.is_ascii()
        {
            continue;
        }
        let Ok(value) = u128::from_str_radix(prefix, 16) else {
            continue;
        };
        let key = value.to_be_bytes();
        if key.iter().all(|byte| byte == &key[0]) {
            continue;
        }
        candidates.entry(key).or_default().push(i);
    }
    let mut budget = manifest.blocks.len() * 4;
    for (offset, window) in old.windows(16).enumerate() {
        if candidates.is_empty() || budget == 0 {
            break;
        }
        let Some(indices) = candidates.get_mut(window) else {
            continue;
        };
        indices.retain(|&i| {
            let length = (manifest.size - i * BLOCK).min(BLOCK);
            let Some(bytes) = old.get(offset..offset + length) else {
                return true;
            };
            if budget == 0 {
                return true;
            }
            budget -= 1;
            if sha256_hex(bytes).eq_ignore_ascii_case(&manifest.blocks[i]) {
                reusable[i] = Some(bytes);
                return false;
            }
            true
        });
        if indices.is_empty() {
            candidates.remove(window);
        }
    }
}

/// The checksum for the complete executable comes from the normal release
/// checksum file. A block list can optimize the transfer but never authorize it.
pub(super) fn reconstruct(
    http: &impl HttpClient,
    delta: &BlockDownload,
    local: &Path,
    checksum: &str,
    progress: &mut dyn FnMut(f64),
) -> Option<Vec<u8>> {
    let response = http.get(&delta.manifest).ok()?;
    if !response.is_success() || response.body.len() > 32 * 1024 {
        return None;
    }
    let manifest: Manifest = serde_json::from_slice(&response.body).ok()?;
    if !(1..=MAX_EXE).contains(&manifest.size)
        || manifest.blocks.len() != manifest.size.div_ceil(BLOCK)
        || manifest
            .blocks
            .iter()
            .any(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return None;
    }
    if std::fs::metadata(local).ok()?.len() > MAX_EXE as u64 {
        return None;
    }
    let old = std::fs::read(local).ok()?;
    let known: HashMap<_, _> = old
        .chunks(BLOCK)
        .map(|bytes| (sha256_hex(bytes).to_ascii_lowercase(), bytes))
        .collect();
    let mut reusable: Vec<_> = manifest
        .blocks
        .iter()
        .enumerate()
        .map(|(i, hash)| {
            known
                .get(&hash.to_ascii_lowercase())
                .copied()
                .filter(|bytes| bytes.len() == (manifest.size - i * BLOCK).min(BLOCK))
        })
        .collect();
    match_shifted(&old, &manifest, &mut reusable);
    let reused: usize = reusable.iter().flatten().map(|bytes| bytes.len()).sum();
    if reused == 0
        || delta
            .zip_bytes
            .is_some_and(|zip| manifest.size - reused >= zip)
    {
        return None;
    }
    let mut result = Vec::with_capacity(manifest.size);
    let mut i = 0;
    while i < reusable.len() {
        if let Some(bytes) = reusable[i] {
            result.extend_from_slice(bytes);
            i += 1;
        } else {
            let start = i * BLOCK;
            while i < reusable.len() && reusable[i].is_none() {
                i += 1;
            }
            let count = manifest.size.min(i * BLOCK) - start;
            let bytes = http.range(&delta.exe, start, count).ok()?;
            if bytes.len() != count {
                return None;
            }
            result.extend_from_slice(&bytes);
        }
        progress(result.len() as f64 / manifest.size as f64);
    }
    sha256_hex(&result)
        .eq_ignore_ascii_case(checksum)
        .then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::HttpResponse;
    use std::sync::Mutex;

    fn assets() -> BlockDownload {
        BlockDownload {
            manifest: "manifest".into(),
            exe: "exe".into(),
            zip_bytes: None,
        }
    }

    struct Source {
        payload: Vec<u8>,
        ranges: Mutex<Vec<(usize, usize)>>,
        corrupt: bool,
    }

    impl HttpClient for Source {
        fn get(&self, url: &str) -> Result<HttpResponse, String> {
            let hashes: Vec<_> = self.payload.chunks(BLOCK).map(sha256_hex).collect();
            let prefixes: Vec<_> = self
                .payload
                .chunks(BLOCK)
                .map(|block| {
                    block
                        .iter()
                        .take(16)
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                })
                .collect();
            let manifest = serde_json::json!({"size": self.payload.len(), "blocks": hashes, "prefixes": prefixes});
            Ok(HttpResponse::new(200, manifest.to_string(), url))
        }

        fn range(&self, _: &str, start: usize, length: usize) -> Result<Vec<u8>, String> {
            self.ranges.lock().unwrap().push((start, length));
            let mut bytes = self.payload[start..start + length].to_vec();
            if self.corrupt {
                bytes[0] ^= 1;
            }
            Ok(bytes)
        }

        fn download(&self, _: &str, _: &Path, _: &mut dyn FnMut(f64)) -> Result<(), String> {
            unreachable!()
        }
    }

    #[test]
    fn reuses_an_embedded_resource_shifted_by_the_linker() {
        let resource = (0..BLOCK).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        let local = std::env::temp_dir().join(snug_core::config::new_guid());
        std::fs::write(&local, [b"old padding".as_slice(), &resource].concat()).unwrap();
        let source = Source {
            payload: [vec![2; BLOCK], resource].concat(),
            ranges: Mutex::default(),
            corrupt: false,
        };
        let result = reconstruct(
            &source,
            &assets(),
            &local,
            &sha256_hex(&source.payload),
            &mut |_| {},
        );
        assert_eq!(result.as_ref(), Some(&source.payload));
        assert_eq!(*source.ranges.lock().unwrap(), [(0, BLOCK)]);
        source.ranges.lock().unwrap().clear();
        let smaller_zip = BlockDownload {
            zip_bytes: Some(BLOCK / 2),
            ..assets()
        };
        assert!(
            reconstruct(
                &source,
                &smaller_zip,
                &local,
                &sha256_hex(&source.payload),
                &mut |_| {}
            )
            .is_none()
        );
        assert!(source.ranges.lock().unwrap().is_empty());
        std::fs::remove_file(local).unwrap();
    }

    #[test]
    fn rebuilds_from_reordered_blocks_and_rejects_wrong_remote_bytes() {
        let old = [vec![1; BLOCK], vec![2; BLOCK]].concat();
        let local = std::env::temp_dir().join(snug_core::config::new_guid());
        std::fs::write(&local, &old).unwrap();
        let mut source = Source {
            payload: [vec![2; BLOCK], vec![3; BLOCK], vec![1; BLOCK], vec![4; 3]].concat(),
            ranges: Mutex::default(),
            corrupt: false,
        };
        let expected = sha256_hex(&source.payload);
        let get = |source: &Source| reconstruct(source, &assets(), &local, &expected, &mut |_| {});
        assert_eq!(get(&source).as_ref(), Some(&source.payload));
        assert_eq!(
            *source.ranges.lock().unwrap(),
            [(BLOCK, BLOCK), (BLOCK * 3, 3)]
        );
        source.corrupt = true;
        assert!(get(&source).is_none());
        assert_eq!(std::fs::read(&local).unwrap(), old);
        std::fs::remove_file(local).unwrap();
    }
}
