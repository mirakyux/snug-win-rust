//! 应用日期版本。Cargo 和用户界面共用 `年.月.日[+修订]`。

use std::fmt;

/// 与根 Cargo.toml 同源的对外版本；当天首版省略末尾的 0。
pub const APP_VERSION: &str = {
    let version = env!("CARGO_PKG_VERSION");
    let bytes = version.as_bytes();
    let len = bytes.len();
    if len >= 2 && bytes[len - 2] == b'+' && bytes[len - 1] == b'0' {
        version.split_at(len - 2).0
    } else {
        version
    }
};

/// 有效公历日期与当天修订号，同时适用于 Windows 的四个 u16 版本字段。
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DateVersion([u16; 4]);

impl DateVersion {
    /// 读取 `年.月.日[+修订]` 或 Windows 四段数值版本；各段不补零。
    pub fn parse(raw: &str) -> Option<Self> {
        let (date, revision) = raw.split_once('+').map_or((raw, None), |(date, revision)| (date, Some(revision)));
        let mut parts: Vec<_> = date.split('.').collect();
        if let Some(revision) = revision {
            if parts.len() != 3 {
                return None;
            }
            parts.push(revision);
        }
        if !(3..=4).contains(&parts.len()) || parts[0].len() != 4 {
            return None;
        }
        let mut values = [0u16; 4];
        for (slot, text) in values.iter_mut().zip(parts) {
            if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit())
                || (text.len() > 1 && text.starts_with('0'))
            {
                return None;
            }
            *slot = text.parse().ok()?;
        }
        let [year, month, day, _] = values;
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
            2 => 28,
            _ => return None,
        };
        (year != 0 && (1..=days).contains(&day)).then_some(Self(values))
    }

    /// Cargo 的第四段只能写为数字构建元数据，如 `2026.12.8+1`。
    pub fn from_cargo(raw: &str) -> Option<Self> {
        let (date, revision) = raw.split_once('+').unwrap_or((raw, "0"));
        if date.split('.').count() != 3 {
            return None;
        }
        Self::parse(&format!("{date}.{revision}"))
    }

    pub fn parts(self) -> [u16; 4] {
        self.0
    }
}

impl fmt::Display for DateVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [year, month, day, revision] = self.0;
        write!(f, "{year}.{month}.{day}")?;
        if revision != 0 {
            write!(f, "+{revision}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_revision_maps_to_public_and_windows_versions() {
        for (cargo, public, resource) in [
            ("2026.12.8", "2026.12.8", [2026, 12, 8, 0]),
            ("2026.12.8+0", "2026.12.8", [2026, 12, 8, 0]),
            ("2026.12.8+1", "2026.12.8+1", [2026, 12, 8, 1]),
            ("2026.12.8+65535", "2026.12.8+65535", [2026, 12, 8, 65535]),
        ] {
            let version = DateVersion::from_cargo(cargo).unwrap();
            assert_eq!(version.to_string(), public);
            assert_eq!(version.parts(), resource);
            assert_eq!(DateVersion::parse(public), Some(version));
        }
        assert_eq!(DateVersion::parse("2026.12.8.0").unwrap().to_string(), "2026.12.8");
        assert_eq!(APP_VERSION, DateVersion::from_cargo(env!("CARGO_PKG_VERSION")).unwrap().to_string());
    }

    #[test]
    fn invalid_dates_and_unrepresentable_revisions_are_rejected() {
        for raw in [
            "2026.2.29", "1900.2.29", "2026.4.31", "2026.0.8", "2026.13.8",
            "2026.12.0", "2026.12.8.65536", "2026.12.08", "2026.12.8.01",
            "0000.1.1", "10000.1.1", "2026.12.8.1.2", "2026.12.8.-1",
        ] {
            assert_eq!(DateVersion::parse(raw), None, "{raw}");
        }
        for raw in ["2026.12.8+abc", "2026.12.8+", "2026.12.8+01", "2026.12.8+65536", "2026.12.8.1"] {
            assert_eq!(DateVersion::from_cargo(raw), None, "{raw}");
        }
        assert!(DateVersion::parse("2000.2.29").is_some());
        assert!(DateVersion::parse("2028.2.29").is_some());
    }
}
