//! Texts by key, one JSON file per language in `locales/` (PLAN.md 8.2).
//! Default: the Windows display language; missing language or key → English.
//! Adding a language = adding `locales/<code>.json` and one line below.

use std::collections::HashMap;
use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};

const LOCALES: &[(&str, &str)] = &[
    ("en", include_str!("../locales/en.json")),
    ("fr", include_str!("../locales/fr.json")),
];

pub struct I18n {
    pub lang: String,
    texts: HashMap<String, String>,
    fallback: HashMap<String, String>,
}

/// Language codes that have a file.
pub fn available() -> Vec<&'static str> {
    LOCALES.iter().map(|(c, _)| *c).collect()
}

/// "fr" from the Windows display language (fr-FR, fr-MA…).
pub fn system_language() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, Some(&mut buf), 0) };
    let name = String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize]);
    name.split('-').next().unwrap_or("en").to_ascii_lowercase()
}

fn parse(json: &str) -> HashMap<String, String> {
    serde_json::from_str(json).unwrap_or_default()
}

impl I18n {
    /// `setting` is the config value: "auto" or a language code.
    pub fn new(setting: &str) -> Self {
        let wanted = if setting == "auto" || setting.is_empty() { system_language() } else { setting.to_string() };
        let found = LOCALES.iter().find(|(c, _)| *c == wanted);
        let lang = found.map(|(c, _)| c.to_string()).unwrap_or_else(|| "en".into());
        Self {
            texts: parse(found.map(|(_, j)| *j).unwrap_or(LOCALES[0].1)),
            fallback: parse(LOCALES[0].1),
            lang,
        }
    }

    /// Every text in this language (English where missing), for the settings page.
    pub fn all(&self) -> HashMap<String, String> {
        let mut m = self.fallback.clone();
        m.extend(self.texts.clone());
        m
    }

    /// Text for `key`, with `{name}` placeholders filled from `args`.
    pub fn t(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut s = self
            .texts
            .get(key)
            .or_else(|| self.fallback.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string());
        for (k, v) in args {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_every_english_key() {
        let en = parse(LOCALES[0].1);
        assert!(!en.is_empty());
        for (code, json) in LOCALES {
            let other = parse(json);
            for k in en.keys() {
                assert!(other.contains_key(k), "{code} is missing {k}");
            }
        }
    }

    #[test]
    fn fills_placeholders_and_falls_back() {
        let i = I18n::new("xx");
        assert_eq!(i.lang, "en");
        assert_eq!(i.t("desktop.default", &[("n", "2")]), "Desktop 2");
        assert_eq!(i.t("no.such.key", &[]), "no.such.key");
        assert_eq!(I18n::new("fr").t("desktop.default", &[("n", "2")]), "Bureau 2");
    }
}
