//! Pack the catalog without adding a platform or compression dependency to snug-core.

use std::collections::HashMap;
use std::path::PathBuf;

#[path = "src/phone_models/packed.rs"]
mod packed;

fn main() {
    const SOURCE: &str = "../../assets/phone-models.json";
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-changed=src/phone_models/packed.rs");
    let json = std::fs::read(SOURCE).expect("read phone-models.json");
    let bytes = pack(&json);
    assert!(
        packed::unpack(&bytes) == json,
        "catalog compression lost data"
    );
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("phone-models.pack"), bytes).unwrap();
}

// Look up the previous occurrence of each four-byte prefix. Only reference
// completed runs, so unpacking needs a single copy per match.
fn pack(input: &[u8]) -> Vec<u8> {
    let mut recent = HashMap::new();
    let mut out = Vec::new();
    let mut cursor = 0;
    for (i, key) in input.windows(4).enumerate() {
        let Some(previous) = recent.insert(key, i) else {
            continue;
        };
        let distance = i - previous;
        if i < cursor || !(4..=u16::MAX as usize).contains(&distance) {
            continue;
        }
        let len = input[previous..i]
            .iter()
            .zip(&input[i..])
            .take(128)
            .take_while(|(a, b)| a == b)
            .count();
        literals(&mut out, &input[cursor..i]);
        out.push(0x80 | (len - 1) as u8);
        out.extend_from_slice(&(distance as u16).to_le_bytes());
        cursor = i + len;
    }
    literals(&mut out, &input[cursor..]);
    out
}

fn literals(out: &mut Vec<u8>, bytes: &[u8]) {
    for chunk in bytes.chunks(128) {
        out.push((chunk.len() - 1) as u8);
        out.extend_from_slice(chunk);
    }
}
