//! Translated interface strings, one JSON file per namespace and language.

use crate::config::Language;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

static CURRENT: AtomicU8 = AtomicU8::new(0);
static ENGLISH: OnceLock<HashMap<String, String>> = OnceLock::new();
static SPANISH: OnceLock<HashMap<String, String>> = OnceLock::new();

const NAMESPACES: [(&str, &str, &str); 13] = [
    (
        "common",
        include_str!("../assets/locales/en/common.json"),
        include_str!("../assets/locales/es/common.json"),
    ),
    (
        "shell",
        include_str!("../assets/locales/en/shell.json"),
        include_str!("../assets/locales/es/shell.json"),
    ),
    (
        "sidebar",
        include_str!("../assets/locales/en/sidebar.json"),
        include_str!("../assets/locales/es/sidebar.json"),
    ),
    (
        "onboarding",
        include_str!("../assets/locales/en/onboarding.json"),
        include_str!("../assets/locales/es/onboarding.json"),
    ),
    (
        "meetings",
        include_str!("../assets/locales/en/meetings.json"),
        include_str!("../assets/locales/es/meetings.json"),
    ),
    (
        "live",
        include_str!("../assets/locales/en/live.json"),
        include_str!("../assets/locales/es/live.json"),
    ),
    (
        "summary",
        include_str!("../assets/locales/en/summary.json"),
        include_str!("../assets/locales/es/summary.json"),
    ),
    (
        "chat",
        include_str!("../assets/locales/en/chat.json"),
        include_str!("../assets/locales/es/chat.json"),
    ),
    (
        "settings",
        include_str!("../assets/locales/en/settings.json"),
        include_str!("../assets/locales/es/settings.json"),
    ),
    (
        "engine",
        include_str!("../assets/locales/en/engine.json"),
        include_str!("../assets/locales/es/engine.json"),
    ),
    (
        "tray",
        include_str!("../assets/locales/en/tray.json"),
        include_str!("../assets/locales/es/tray.json"),
    ),
    (
        "errors",
        include_str!("../assets/locales/en/errors.json"),
        include_str!("../assets/locales/es/errors.json"),
    ),
    (
        "updates",
        include_str!("../assets/locales/en/updates.json"),
        include_str!("../assets/locales/es/updates.json"),
    ),
];

fn load(language: Language) -> HashMap<String, String> {
    let mut merged = HashMap::new();
    for (namespace, english, spanish) in NAMESPACES {
        let source = match language {
            Language::English => english,
            Language::Spanish => spanish,
        };
        let entries: HashMap<String, String> = serde_json::from_str(source)
            .unwrap_or_else(|err| panic!("locale {namespace}.json is valid JSON: {err}"));
        for (key, value) in entries {
            if merged.insert(key.clone(), value).is_some() {
                panic!("duplicate key {key:?} in locale {namespace}.json");
            }
        }
    }
    merged
}

fn catalogue(language: Language) -> &'static HashMap<String, String> {
    match language {
        Language::English => ENGLISH.get_or_init(|| load(Language::English)),
        Language::Spanish => SPANISH.get_or_init(|| load(Language::Spanish)),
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
    let text = t(key);
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open + 1..];
        if let Some(close) = tail.find('}') {
            let name = &tail[..close];
            if let Some((_, value)) = args.iter().find(|(arg, _)| *arg == name) {
                out.push_str(value);
                rest = &tail[close + 1..];
                continue;
            }
        }
        out.push('{');
        rest = tail;
    }
    out.push_str(rest);
    out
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
    use std::collections::{BTreeSet, HashSet};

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
    fn namespace_files_match_and_have_no_duplicates() {
        let mut seen: HashSet<String> = HashSet::new();
        for (namespace, english, spanish) in NAMESPACES {
            let en: HashMap<String, String> = serde_json::from_str(english)
                .unwrap_or_else(|err| panic!("{namespace}.json is valid JSON: {err}"));
            let es: HashMap<String, String> = serde_json::from_str(spanish)
                .unwrap_or_else(|err| panic!("{namespace}.json is valid JSON: {err}"));
            let en_keys: BTreeSet<_> = en.keys().collect();
            let es_keys: BTreeSet<_> = es.keys().collect();
            assert_eq!(en_keys, es_keys, "mismatched keys in {namespace}.json");
            for key in en.keys() {
                assert!(
                    seen.insert(key.clone()),
                    "duplicate key {key:?} in {namespace}.json"
                );
            }
        }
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
    fn arguments_do_not_expand_placeholders() {
        let output = t_args(
            "Downloading {label}…",
            &[("label", "/tmp/{reason}.md".to_string())],
        );
        assert!(output.contains("/tmp/{reason}.md"), "{output}");
        let repeated = t_args("{a} and {a}", &[("a", "{b}".to_string())]);
        assert_eq!(repeated, "{b} and {b}");
    }

    #[test]
    fn spanish_lookup_uses_catalogue() {
        assert_eq!(t_for(Language::English, "Cancel"), "Cancel");
        assert_eq!(t_for(Language::Spanish, "Cancel"), "Cancelar");
        assert_eq!(t_for(Language::English, "missing.key"), "missing.key");
    }
}
