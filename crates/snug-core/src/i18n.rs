//! Application language. Only display text depends on the current language;
//! configuration values, monitor identities and user input keep their own format.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Language {
    #[default]
    System,
    Chinese,
    English,
    Japanese,
}

impl Language {
    pub const ALL: [Self; 4] = [Self::System, Self::Chinese, Self::English, Self::Japanese];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => current().select("跟随系统", "System default", "システム設定"),
            Self::Chinese => "简体中文",
            Self::English => "English",
            Self::Japanese => "日本語",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Chinese => "zh-CN",
            Self::English => "en",
            Self::Japanese => "ja",
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        match tag
            .trim()
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "zh" => Self::Chinese,
            "en" => Self::English,
            "ja" => Self::Japanese,
            _ => Self::System,
        }
    }

    pub fn select<T>(self, zh: T, en: T, ja: T) -> T {
        match self {
            Self::English => en,
            Self::Japanese => ja,
            Self::Chinese | Self::System => zh,
        }
    }
}

// Secondary viewports and background tasks share the resolved preference.
static ACTIVE: AtomicU8 = AtomicU8::new(Language::Chinese as u8);
thread_local! {
    static OVERRIDE: Cell<Option<Language>> = const { Cell::new(None) };
}

pub fn activate(preference: Language, system: Language) {
    let language = if preference == Language::System {
        system
    } else {
        preference
    };
    ACTIVE.store(language as u8, Ordering::Relaxed);
}

pub fn current() -> Language {
    OVERRIDE
        .get()
        .unwrap_or_else(|| Language::ALL[ACTIVE.load(Ordering::Relaxed) as usize])
}

/// Render one language independently, without changing concurrent windows or tests.
pub fn with_language<T>(language: Language, run: impl FnOnce() -> T) -> T {
    struct Reset(Option<Language>);
    impl Drop for Reset {
        fn drop(&mut self) {
            OVERRIDE.set(self.0);
        }
    }
    let _reset = Reset(OVERRIDE.replace(Some(language)));
    run()
}

/// Keep all three variants at the call site so a missing translation fails to build.
#[macro_export]
macro_rules! tr {
    ($zh:literal, $en:literal, $ja:literal $(,)?) => {
        $crate::i18n::current().select($zh, $en, $ja)
    };
}

/// Check every format string and only evaluate arguments in the selected branch.
#[macro_export]
macro_rules! trf {
    ($zh:literal, $en:literal, $ja:literal $(, $($args:tt)*)?) => {
        match $crate::i18n::current() {
            $crate::i18n::Language::English => format!($en $(, $($args)*)?),
            $crate::i18n::Language::Japanese => format!($ja $(, $($args)*)?),
            _ => format!($zh $(, $($args)*)?),
        }
    };
}

pub fn screen_name(name: &str) -> &str {
    match name {
        crate::PHONE_SCREEN_NAME => tr!("Snug 手机屏", "Snug Phone", "Snug スマホ画面"),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localized_formatting_is_scoped_and_evaluates_once() {
        let count = Cell::new(0);
        let name = "My 自定义画面";
        with_language(Language::Japanese, || {
            assert_eq!(screen_name(name), name);
            let text = trf!("屏幕 {name}：{}", "Screen {name}: {}", "{name}：{}", {
                count.set(count.get() + 1);
                42
            });
            assert_eq!(text, "My 自定义画面：42");
            assert_eq!(count.get(), 1);
            with_language(Language::English, || {
                assert_eq!(Language::System.label(), "System default")
            });
            assert_eq!(Language::System.label(), "システム設定");
        });
        assert_eq!(current(), Language::Chinese);
    }
}
