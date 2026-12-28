//! Lightweight, zero-FFI, multi-OS internationalization crate for OLC & `olc-viz`.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// Supported UI languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    En = 0,
    Fr = 1,
}

impl Lang {
    /// Short ISO 639-1 code.
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Fr => "fr",
        }
    }

    /// Native display name for language selectors.
    pub fn label(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Fr => "Français",
        }
    }

    /// Parse a locale or CLI string (e.g. `"fr_FR.UTF-8"`, `"fr-FR"`, `"fr"`) into a [`Lang`].
    pub fn from_locale_str(raw: &str) -> Self {
        let lower = raw.trim().to_ascii_lowercase();
        if lower == "fr" || lower.starts_with("fr_") || lower.starts_with("fr-") {
            Self::Fr
        } else {
            Self::En
        }
    }
}

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);
static FR_CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();

fn fr_catalog() -> &'static HashMap<String, String> {
    FR_CATALOG.get_or_init(|| {
        let raw = include_str!("../locales/fr.json");
        serde_json::from_str::<HashMap<String, String>>(raw)
            .expect("embedded locales/fr.json must be valid JSON")
    })
}

/// Detect the system UI language from standard locale environment variables.
pub fn detect_system_lang() -> Lang {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty()
                && !trimmed.eq_ignore_ascii_case("c")
                && !trimmed.eq_ignore_ascii_case("posix")
            {
                return Lang::from_locale_str(trimmed);
            }
        }
    }
    Lang::En
}

/// Initialize the active language from an optional CLI flag (`"auto"`, `"en"`, `"fr"`).
pub fn init(cli_lang: Option<&str>) {
    let lang = match cli_lang.map(str::trim) {
        Some(val) if !val.is_empty() && !val.eq_ignore_ascii_case("auto") => {
            Lang::from_locale_str(val)
        }
        _ => detect_system_lang(),
    };
    set_lang(lang);
    // Warm up the embedded catalog once at startup.
    let _ = fr_catalog();
}

/// Set the active UI language at runtime (takes effect immediately on next frame).
pub fn set_lang(lang: Lang) {
    ACTIVE_LANG.store(lang as u8, Ordering::Relaxed);
}

/// Return the currently active UI language.
pub fn current_lang() -> Lang {
    match ACTIVE_LANG.load(Ordering::Relaxed) {
        1 => Lang::Fr,
        _ => Lang::En,
    }
}

/// Translate a static UI string for a specific [`Lang`].
pub fn tr_for(lang: Lang, key: &str) -> &str {
    match lang {
        Lang::En => key,
        Lang::Fr => fr_catalog().get(key).map_or(key, |s| s.as_str()),
    }
}

/// Translate a UI string into the currently active language.
#[inline]
pub fn tr(key: &str) -> &str {
    tr_for(current_lang(), key)
}

/// Translate `key` and replace `{name}` placeholders from `args`.
pub fn tr_fmt_for(lang: Lang, key: &str, args: &[(&str, &str)]) -> String {
    let mut out = tr_for(lang, key).to_owned();
    for (k, v) in args {
        let needle = format!("{{{k}}}");
        out = out.replace(&needle, v);
    }
    out
}

/// Translate `key` in the active language and substitute `{name}` placeholders.
pub fn tr_fmt(key: &str, args: &[(&str, &str)]) -> String {
    tr_fmt_for(current_lang(), key, args)
}

/// Translate a singular/plural pair for `count`, substituting `{n}`.
pub fn tr_n_for(lang: Lang, singular: &str, plural: &str, count: usize) -> String {
    let use_singular = match lang {
        Lang::En => count == 1,
        Lang::Fr => count <= 1,
    };
    let template = if use_singular { singular } else { plural };
    let count_str = count.to_string();
    tr_fmt_for(lang, template, &[("n", &count_str)])
}

/// Translate a singular/plural pair in the active language, substituting `{n}`.
pub fn tr_n(singular: &str, plural: &str, count: usize) -> String {
    tr_n_for(current_lang(), singular, plural, count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn extract_placeholders(s: &str) -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        let mut rest = s;
        while let Some(open) = rest.find('{') {
            let after = &rest[open + 1..];
            if let Some(close) = after.find('}') {
                let name = &after[..close];
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    set.insert(name.to_owned());
                }
                rest = &after[close + 1..];
            } else {
                break;
            }
        }
        set
    }

    #[test]
    fn locale_parsing_handles_standard_formats() {
        assert_eq!(Lang::from_locale_str("fr"), Lang::Fr);
        assert_eq!(Lang::from_locale_str("fr_FR.UTF-8"), Lang::Fr);
        assert_eq!(Lang::from_locale_str("FR-CA"), Lang::Fr);
        assert_eq!(Lang::from_locale_str("en_US.UTF-8"), Lang::En);
        assert_eq!(Lang::from_locale_str("C"), Lang::En);
        assert_eq!(Lang::from_locale_str(""), Lang::En);
    }

    #[test]
    fn tr_fmt_and_tr_n_work_for_en_and_fr() {
        assert_eq!(tr_for(Lang::En, "File"), "File");
        assert_eq!(tr_for(Lang::Fr, "File"), "Fichier");
        assert_eq!(tr_for(Lang::Fr, "UnknownKeyXYZ"), "UnknownKeyXYZ");

        assert_eq!(
            tr_fmt_for(Lang::En, "{n} fixtures", &[("n", "4")]),
            "4 fixtures"
        );
        assert_eq!(tr_n_for(Lang::En, "{n} item", "{n} items", 0), "0 items");
        assert_eq!(tr_n_for(Lang::En, "{n} item", "{n} items", 1), "1 item");
        assert_eq!(tr_n_for(Lang::Fr, "{n} item", "{n} items", 0), "0 item");
    }

    #[test]
    fn embedded_fr_json_is_valid_non_empty_and_preserves_placeholders() {
        let cat = fr_catalog();
        assert!(!cat.is_empty(), "fr.json must not be empty");
        for (k, v) in cat {
            assert!(!k.trim().is_empty(), "empty key in fr.json");
            assert!(!v.trim().is_empty(), "empty translation for key {k:?}");
            assert_eq!(
                extract_placeholders(k),
                extract_placeholders(v),
                "placeholder mismatch for key {k:?} -> {v:?}"
            );
        }
    }
}
