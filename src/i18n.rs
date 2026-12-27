//! Translated interface strings, one JSON file per language.

use crate::config::Language;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

static CURRENT: AtomicU8 = AtomicU8::new(0);
static ENGLISH: OnceLock<HashMap<String, String>> = OnceLock::new();
static SPANISH: OnceLock<HashMap<String, String>> = OnceLock::new();

fn load(source: &'static str) -> HashMap<String, String> {
    serde_json::from_str(source).expect("locale file is valid JSON")
}

fn catalogue(language: Language) -> &'static HashMap<String, String> {
    match language {
        Language::English => ENGLISH.get_or_init(|| load(include_str!("../assets/locales/en.json"))),
        Language::Spanish => SPANISH.get_or_init(|| load(include_str!("../assets/locales/es.json"))),
    }
}

pub fn set_language(language: Language) {
    CURRENT.store(
        match language {
            Language::English => 0,
            Language::Spanish => 1,
        },
        Ordering::Relaxed,
    );
}

pub fn language() -> Language {
    if CURRENT.load(Ordering::Relaxed) == 1 {
        Language::Spanish
    } else {
        Language::English
    }
}

pub fn t(key: &str) -> String {
    t_for(language(), key)
}

pub fn t_for(language: Language, key: &str) -> String {
    catalogue(language)
        .get(key)
        .or_else(|| catalogue(Language::English).get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

pub fn t_args(key: &str, args: &[(&str, String)]) -> String {
    let mut text = t(key);
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

/// Translate an English key, optionally filling `{name}` placeholders.
#[macro_export]
macro_rules! tr {
    ($key:literal) => {
        $crate::i18n::t($key)
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::t_args(
            $key,
            &[$((stringify!($name), ($value).to_string())),+],
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(text: &str) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            let tail = &rest[start + 1..];
            let Some(end) = tail.find('}') else {
                break;
            };
            names.insert(tail[..end].to_string());
            rest = &tail[end + 1..];
        }
        names
    }

    #[test]
    fn locale_files_have_the_same_keys() {
        let english: BTreeSet<_> = catalogue(Language::English).keys().collect();
        let spanish: BTreeSet<_> = catalogue(Language::Spanish).keys().collect();
        assert_eq!(english, spanish);
    }

    #[test]
    fn translations_keep_placeholders() {
        for (key, spanish) in catalogue(Language::Spanish) {
            let english = catalogue(Language::English)
                .get(key)
                .unwrap_or_else(|| panic!("missing English key: {key}"));
            assert!(!spanish.trim().is_empty(), "empty translation: {key}");
            assert_eq!(
                placeholders(english),
                placeholders(spanish),
                "placeholder mismatch: {key}"
            );
        }
    }

    #[test]
    fn spanish_lookup_uses_catalogue() {
        assert_eq!(t_for(Language::English, "Cancel"), "Cancel");
        assert_eq!(t_for(Language::Spanish, "Cancel"), "Cancelar");
        assert_eq!(t_for(Language::English, "missing.key"), "missing.key");
    }
}
