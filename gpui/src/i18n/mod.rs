//! Minimal interface localisation.
//!
//! English strings stay in the source as the keys: [`t`] looks the literal up
//! in the active language's table and falls back to the English text when a
//! translation is missing, so untranslated surfaces degrade gracefully
//! instead of showing blanks or keys. Adding a language means adding one
//! sorted table module and one [`Language`] variant; no call sites change.
//!
//! The active language is a process-global set from `Settings` at startup
//! and whenever the user switches it in Settings (the whole UI re-renders
//! on `cx.notify()`, so no restart is needed). The default preference,
//! [`Language::System`], follows the operating system's locale and is
//! resolved to a concrete language when applied.

mod ar;
mod de;
mod es;
mod fr;
mod ja;
mod ko;
mod pt;
mod ru;
mod tr;
mod vi;
mod zh_cn;

use std::sync::atomic::{AtomicU8, Ordering};

/// Interface language preference: follow the system locale (the default),
/// or one of the 12 languages shipped in both the desktop and web apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    System,
    English,
    Portuguese,
    Spanish,
    French,
    German,
    SimplifiedChinese,
    Japanese,
    Korean,
    Russian,
    Vietnamese,
    Arabic,
    Turkish,
}

impl Language {
    /// Stable id persisted in `settings.json` (BCP 47 where one exists).
    pub fn as_str(self) -> &'static str {
        match self {
            Language::System => "system",
            Language::English => "en",
            Language::Portuguese => "pt",
            Language::Spanish => "es",
            Language::French => "fr",
            Language::German => "de",
            Language::SimplifiedChinese => "zh-CN",
            Language::Japanese => "ja",
            Language::Korean => "ko",
            Language::Russian => "ru",
            Language::Vietnamese => "vi",
            Language::Arabic => "ar",
            Language::Turkish => "tr",
        }
    }

    pub fn parse(s: &str) -> Language {
        match s {
            "en" => Language::English,
            "pt" => Language::Portuguese,
            "es" => Language::Spanish,
            "fr" => Language::French,
            "de" => Language::German,
            "zh-CN" | "zh" => Language::SimplifiedChinese,
            "ja" => Language::Japanese,
            "ko" => Language::Korean,
            "ru" => Language::Russian,
            "vi" => Language::Vietnamese,
            "ar" => Language::Arabic,
            "tr" => Language::Turkish,
            // "system", a missing value, or anything unknown: follow the OS.
            _ => Language::System,
        }
    }

    /// The language's own name, shown in the language picker. The system
    /// option is labelled in the active language.
    pub fn native_name(self) -> &'static str {
        match self {
            Language::System => t("Follow system"),
            Language::English => "English",
            Language::Portuguese => "Português",
            Language::Spanish => "Español",
            Language::French => "Français",
            Language::German => "Deutsch",
            Language::SimplifiedChinese => "简体中文",
            Language::Japanese => "日本語",
            Language::Korean => "한국어",
            Language::Russian => "Русский",
            Language::Vietnamese => "Tiếng Việt",
            Language::Arabic => "العربية",
            Language::Turkish => "Türkçe",
        }
    }

    /// The concrete language this preference resolves to right now.
    fn resolved(self) -> Language {
        match self {
            Language::System => system_language(),
            concrete => concrete,
        }
    }

    pub const ALL: [Language; 13] = [
        Language::System,
        Language::English,
        Language::Portuguese,
        Language::Spanish,
        Language::French,
        Language::German,
        Language::SimplifiedChinese,
        Language::Japanese,
        Language::Korean,
        Language::Russian,
        Language::Vietnamese,
        Language::Arabic,
        Language::Turkish,
    ];
}

/// Map a locale identifier (`zh_CN.UTF-8`, `pt-BR`, `en-US`, …) to a
/// shipped language; anything else falls back to English.
fn language_for_locale(locale: &str) -> Language {
    let locale = locale.trim().to_ascii_lowercase();
    let matches_prefix = |prefix: &str| {
        locale == prefix
            || locale
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('_') || rest.starts_with('-'))
    };
    if matches_prefix("zh") {
        Language::SimplifiedChinese
    } else if matches_prefix("pt") {
        Language::Portuguese
    } else if matches_prefix("es") {
        Language::Spanish
    } else if matches_prefix("fr") {
        Language::French
    } else if matches_prefix("de") {
        Language::German
    } else if matches_prefix("ja") {
        Language::Japanese
    } else if matches_prefix("ko") {
        Language::Korean
    } else if matches_prefix("ru") {
        Language::Russian
    } else if matches_prefix("vi") {
        Language::Vietnamese
    } else if matches_prefix("ar") {
        Language::Arabic
    } else if matches_prefix("tr") {
        Language::Turkish
    } else {
        Language::English
    }
}

/// Language from the Unix locale environment variables, in precedence
/// order `LC_ALL`, `LANGUAGE`, `LC_MESSAGES`, `LANG` (gettext gives
/// `LANGUAGE`, a colon-separated preference list, priority over `LANG`).
/// The first non-empty variable decides; an explicit `C`/`POSIX` locale
/// means English messages and stops the search instead of falling
/// through to a lower-precedence variable.
fn language_from_locale_vars(vars: impl Fn(&str) -> Option<String>) -> Option<Language> {
    for var in ["LC_ALL", "LANGUAGE", "LC_MESSAGES", "LANG"] {
        if let Some(value) = vars(var) {
            let first = value.split(':').next().unwrap_or_default().trim();
            if first.is_empty() {
                continue;
            }
            if first == "C" || first == "POSIX" {
                return Some(Language::English);
            }
            return Some(language_for_locale(first));
        }
    }
    None
}

/// The platform's own locale setting, without new dependencies:
/// `GetUserDefaultLocaleName` on Windows and `AppleLocale` on macOS
/// (GUI apps there often have no locale variables set). `None` on other
/// platforms, where the environment variables are the source.
fn native_system_language() -> Option<Language> {
    #[cfg(windows)]
    {
        // SAFETY: fixed-size buffer, the API writes at most `len` UTF-16
        // code units including the null terminator and returns the count.
        unsafe {
            extern "system" {
                fn GetUserDefaultLocaleName(
                    locale_name: *mut u16,
                    locale_name_len: i32,
                ) -> i32;
            }
            let mut buffer = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
            let written = GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32);
            if written > 1 {
                let name = String::from_utf16_lossy(&buffer[..(written - 1) as usize]);
                return Some(language_for_locale(&name));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleLocale"])
            .output()
        {
            if output.status.success() {
                return Some(language_for_locale(&String::from_utf8_lossy(
                    &output.stdout,
                )));
            }
        }
    }
    None
}

/// The operating system's preferred language: the platform locale setting
/// where one exists, otherwise the Unix locale environment variables.
fn system_language() -> Language {
    native_system_language()
        .or_else(|| language_from_locale_vars(|var| std::env::var(var).ok()))
        .unwrap_or(Language::English)
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set_language(language: Language) {
    let code = match language.resolved() {
        Language::SimplifiedChinese => 1,
        Language::Portuguese => 2,
        Language::Spanish => 3,
        Language::French => 4,
        Language::German => 5,
        Language::Japanese => 6,
        Language::Korean => 7,
        Language::Russian => 8,
        Language::Vietnamese => 9,
        Language::Arabic => 10,
        Language::Turkish => 11,
        _ => 0,
    };
    CURRENT.store(code, Ordering::Relaxed);
}

/// The concrete language currently in effect (never [`Language::System`]).
pub fn language() -> Language {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Language::SimplifiedChinese,
        2 => Language::Portuguese,
        3 => Language::Spanish,
        4 => Language::French,
        5 => Language::German,
        6 => Language::Japanese,
        7 => Language::Korean,
        8 => Language::Russian,
        9 => Language::Vietnamese,
        10 => Language::Arabic,
        11 => Language::Turkish,
        _ => Language::English,
    }
}

/// Serialises tests that read or set the process-global language and
/// restores the previous language on drop, so parallel tests cannot
/// observe each other's language.
#[cfg(test)]
pub(crate) struct LanguageTestGuard {
    previous: Language,
    _lock: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl Drop for LanguageTestGuard {
    fn drop(&mut self) {
        set_language(self.previous);
    }
}

#[cfg(test)]
pub(crate) fn language_test_guard(initial: Language) -> LanguageTestGuard {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let lock = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = language();
    set_language(initial);
    LanguageTestGuard { previous, _lock: lock }
}

/// Translate a UI literal into the active language, falling back to the
/// English source text when no translation exists.
pub fn t(english: &'static str) -> &'static str {
    lookup(english).unwrap_or(english)
}

/// Translate a template with `{name}` placeholders, then substitute the
/// given values. The English template is the key, so in English (or when a
/// translation is missing) the result is the template with values filled
/// in, unchanged.
pub fn tf(template: &'static str, args: &[(&str, &str)]) -> String {
    // Scan the template once and append values literally, so a value that
    // itself contains "{name}" (e.g. a device name) is never substituted.
    let template = t(template);
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => match args.iter().find(|(name, _)| *name == &after[..close]) {
                Some((_, value)) => {
                    out.push_str(value);
                    rest = &after[close + 1..];
                }
                None => {
                    out.push('{');
                    rest = after;
                }
            },
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Like [`t`] for strings that are not `'static` (e.g. a `SharedString`
/// description): returns the translation when one exists.
pub fn lookup(english: &str) -> Option<&'static str> {
    let table = match language() {
        Language::SimplifiedChinese => zh_cn::TABLE,
        Language::Portuguese => pt::TABLE,
        Language::Spanish => es::TABLE,
        Language::French => fr::TABLE,
        Language::German => de::TABLE,
        Language::Japanese => ja::TABLE,
        Language::Korean => ko::TABLE,
        Language::Russian => ru::TABLE,
        Language::Vietnamese => vi::TABLE,
        Language::Arabic => ar::TABLE,
        Language::Turkish => tr::TABLE,
        // English is the source language; `language()` never returns System.
        _ => return None,
    };
    table
        .binary_search_by(|(key, _)| key.cmp(&english))
        .ok()
        .map(|index| table[index].1)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const ALL_TABLES: &[(&str, &[(&str, &str)])] = &[
        ("zh-CN", zh_cn::TABLE),
        ("pt", pt::TABLE),
        ("es", es::TABLE),
        ("fr", fr::TABLE),
        ("de", de::TABLE),
        ("ja", ja::TABLE),
        ("ko", ko::TABLE),
        ("ru", ru::TABLE),
        ("vi", vi::TABLE),
        ("ar", ar::TABLE),
        ("tr", tr::TABLE),
    ];

    #[test]
    fn tables_are_sorted_and_unique() {
        for (name, table) in ALL_TABLES {
            for pair in table.windows(2) {
                assert!(
                    pair[0].0 < pair[1].0,
                    "{name}: table out of order or duplicate: {:?} >= {:?}",
                    pair[0].0,
                    pair[1].0
                );
            }
        }
    }

    #[test]
    fn all_tables_have_matching_keys() {
        let expected: Vec<&str> = zh_cn::TABLE.iter().map(|(k, _)| *k).collect();
        for (name, table) in ALL_TABLES {
            let actual: Vec<&str> = table.iter().map(|(k, _)| *k).collect();
            assert_eq!(actual, expected, "{name}: keys do not match zh-CN");
        }
    }

    #[test]
    fn english_falls_back_to_source() {
        let _guard = language_test_guard(Language::English);
        assert_eq!(t("Settings"), "Settings");
        set_language(Language::SimplifiedChinese);
        assert_eq!(t("Settings"), "设置");
        assert_eq!(t("No such string"), "No such string");
        set_language(Language::English);
    }

    #[test]
    fn templates_substitute_placeholders() {
        let _guard = language_test_guard(Language::English);
        assert_eq!(
            tf("{n} supported devices found", &[("n", "3")]),
            "3 supported devices found"
        );
        set_language(Language::SimplifiedChinese);
        assert_eq!(
            tf("{n} supported devices found", &[("n", "3")]),
            "找到 3 台支持的设备"
        );
        // Unknown templates fall back to the English text, still substituted.
        assert_eq!(tf("Hello {name}", &[("name", "x")]), "Hello x");
        set_language(Language::English);
    }

    #[test]
    fn template_values_are_not_resubstituted() {
        let _guard = language_test_guard(Language::English);
        // A device name containing a placeholder stays literal.
        assert_eq!(
            tf(
                "{name} - {percent}% (Charging)",
                &[("name", "Mouse {percent}"), ("percent", "50")]
            ),
            "Mouse {percent} - 50% (Charging)"
        );
        // Unknown placeholders are preserved as written.
        assert_eq!(tf("Hello {name}", &[("other", "x")]), "Hello {name}");
    }

    #[test]
    fn language_ids_round_trip() {
        for language in Language::ALL {
            assert_eq!(Language::parse(language.as_str()), language);
        }
        assert_eq!(Language::default(), Language::System);
        assert_eq!(Language::parse(""), Language::System);
        assert_eq!(Language::parse("zh"), Language::SimplifiedChinese);
        assert_eq!(Language::parse("nl"), Language::System);
    }

    #[test]
    fn locales_map_to_shipped_languages() {
        for (locale, expected) in [
            ("zh", Language::SimplifiedChinese),
            ("zh_CN.UTF-8", Language::SimplifiedChinese),
            ("zh-Hans-CN", Language::SimplifiedChinese),
            ("zh-TW", Language::SimplifiedChinese),
            ("ZH_cn", Language::SimplifiedChinese),
            ("pt", Language::Portuguese),
            ("pt_BR.UTF-8", Language::Portuguese),
            ("es-ES", Language::Spanish),
            ("fr_FR", Language::French),
            ("de-DE", Language::German),
            ("ja_JP.UTF-8", Language::Japanese),
            ("ko-KR", Language::Korean),
            ("ru_RU", Language::Russian),
            ("vi-VN", Language::Vietnamese),
            ("ar_SA", Language::Arabic),
            ("tr-TR", Language::Turkish),
            ("en", Language::English),
            ("en_US.UTF-8", Language::English),
            ("en-GB", Language::English),
            ("nl_NL", Language::English),
            ("C", Language::English),
            ("", Language::English),
        ] {
            assert_eq!(language_for_locale(locale), expected, "{locale}");
        }
    }

    #[test]
    fn locale_variable_precedence() {
        let vars = |pairs: &[(&str, &str)]| {
            let pairs: Vec<(String, String)> = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| k == name)
                    .map(|(_, v)| v.clone())
            }
        };
        // LANGUAGE beats LANG, as in gettext.
        assert_eq!(
            language_from_locale_vars(vars(&[
                ("LANG", "en_US.UTF-8"),
                ("LANGUAGE", "zh_CN:en"),
            ])),
            Some(Language::SimplifiedChinese)
        );
        // An explicit C locale stops the search with English.
        assert_eq!(
            language_from_locale_vars(vars(&[("LC_ALL", "C"), ("LANG", "zh_CN.UTF-8")])),
            Some(Language::English)
        );
        // LC_ALL beats everything else.
        assert_eq!(
            language_from_locale_vars(vars(&[
                ("LC_ALL", "zh_CN.UTF-8"),
                ("LANGUAGE", "en"),
            ])),
            Some(Language::SimplifiedChinese)
        );
        // Empty values fall through; no variables means no opinion.
        assert_eq!(
            language_from_locale_vars(vars(&[("LC_ALL", ""), ("LANG", "zh_CN.UTF-8")])),
            Some(Language::SimplifiedChinese)
        );
        assert_eq!(language_from_locale_vars(vars(&[])), None);
    }
}
