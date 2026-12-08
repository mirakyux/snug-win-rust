//! Read-only viewport queries for RustDesk builds advertising `snug_viewport_version: 1`.
//!
//! Stock RustDesk does not implement this protocol. Process presence alone never
//! establishes a remote session, and a failed query is unavailable, not idle.

mod ipc;
mod pipe;
mod stock;

use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RemoteViewport {
    pub session: u32,
    pub width: u32,
    pub height: u32,
}

impl RemoteViewport {
    /// Preserve the controller canvas ratio within the display/encoder limits.
    /// Callers must explicitly opt into applying this instead of the user's mode.
    pub fn display_mode(self) -> Option<(u32, u32)> {
        if self.session == 0
            || !(256..=16384).contains(&self.width)
            || !(256..=16384).contains(&self.height)
        {
            return None;
        }
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        let scale = 1.0_f64
            .min(3840.0 / width.max(height))
            .min(((3840.0 * 2160.0) / (width * height)).sqrt());
        let even = |side: f64| ((side * scale).floor() as u32) & !1;
        let mode = (even(width), even(height));
        (mode.0 >= 256 && mode.1 >= 256).then_some(mode)
    }
}

/// A PID alone can be reused, and controller IDs can restart from the same
/// value when the host restarts. Keep both host and controller generations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostIdentity {
    pub pid: u32,
    pub created: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionIdentity {
    pub host: HostIdentity,
    /// Only the viewport extension exposes a controller connection ID.
    pub controller: Option<u32>,
}

impl SessionIdentity {
    pub fn is_valid(self) -> bool {
        self.host.pid != 0 && self.host.created != 0 && self.controller.is_none_or(|id| id != 0)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SessionSample {
    Active {
        session_id: SessionIdentity,
        viewport: Option<RemoteViewport>,
    },
    Idle,
    #[default]
    Unavailable,
}

/// Query the registered installation. No compatible, authenticated reply means
/// unavailable; an ordinary RustDesk process is not a session signal.
pub fn sample() -> SessionSample {
    static SENSOR: std::sync::OnceLock<std::sync::Mutex<RustDeskSensor>> =
        std::sync::OnceLock::new();
    SENSOR
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .sample()
}

/// Maintains per-process IPC backoff and a single, attributed controlled-host log.
#[derive(Default)]
pub struct RustDeskSensor {
    stock: stock::StockSensor,
}

impl RustDeskSensor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sample(&mut self) -> SessionSample {
        let Some(expected) = installed_executable() else {
            return SessionSample::Unavailable;
        };
        // The viewport extension gives a real connection ID and controller canvas.
        // Ordinary RustDesk still has its read-only connection-count protocol and
        // a conservative, process-scoped controlled-stream log fallback.
        if let Ok(sample) = sample_at(&expected) {
            return sample;
        }
        self.stock.sample(&expected)
    }
}

/// Query a caller-selected RustDesk binary, including a portable installation.
/// The pipe server must belong to this Windows session and this exact image.
pub fn sample_at(expected: &Path) -> std::io::Result<SessionSample> {
    pipe::sample(expected)
}

fn installed_executable() -> Option<PathBuf> {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::core::PCWSTR;

    let key = crate::wide::to_wide(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\RustDesk");
    let name = crate::wide::to_wide("InstallLocation");
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        let mut buffer = [0u16; 32768];
        let mut bytes = std::mem::size_of_val(&buffer) as u32;
        let result = unsafe {
            RegGetValueW(
                root,
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if result.0 == 0 {
            let len = buffer.iter().position(|&unit| unit == 0)?;
            let path = PathBuf::from(String::from_utf16(&buffer[..len]).ok()?).join("rustdesk.exe");
            if path.is_file() {
                return std::fs::canonicalize(path).ok();
            }
        }
    }
    // The installer defaults also cover installations without InstallLocation.
    use windows::Win32::UI::Shell::{
        FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    };
    for folder in [FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86] {
        if let Ok(value) = unsafe { SHGetKnownFolderPath(&folder, KF_FLAG_DEFAULT, None) } {
            let path = unsafe { value.to_string() }.ok().map(PathBuf::from);
            unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(value.0.cast())) };
            if let Some(path) = path.map(|p| p.join("RustDesk").join("rustdesk.exe")) {
                if path.is_file() {
                    return std::fs::canonicalize(path).ok();
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport(width: u32, height: u32) -> RemoteViewport {
        RemoteViewport {
            session: 74,
            width,
            height,
        }
    }

    #[test]
    fn modes_preserve_orientation_and_obey_size_area_and_encoding_limits() {
        assert_eq!(viewport(1080, 2340).display_mode(), Some((1080, 2340)));
        assert_eq!(viewport(2341, 1081).display_mode(), Some((2340, 1080)));
        assert_eq!(viewport(7680, 4320).display_mode(), Some((3840, 2160)));
        for (width, height) in [(4096, 4096), (16384, 10000), (10000, 16384)] {
            let (w, h) = viewport(width, height).display_mode().unwrap();
            assert!(w <= 3840 && h <= 3840 && u64::from(w) * u64::from(h) <= 3840 * 2160);
            assert_eq!((w % 2, h % 2), (0, 0));
        }
        for (width, height) in [(0, 2340), (255, 2340), (u32::MAX, 2340), (256, 16384)] {
            assert!(viewport(width, height).display_mode().is_none());
        }
    }
}
