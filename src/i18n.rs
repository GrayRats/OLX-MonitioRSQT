//! Runtime localisation. Russian source text is the key; `assets/i18n/{en,uk,pl}.json` map it to the
//! other languages. A missing entry falls back to the Russian text, so the UI never shows a blank or a
//! raw identifier. The GUI loads the same dictionaries (`dictionary_json`), so QML and Rust agree.
//! The active language is process-wide and follows the `ui.lang` setting.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

/// `(code, native name)` in the order shown in Settings.
pub const LANGUAGES: &[(&str, &str)] = &[("ru", "Русский"), ("en", "English"), ("uk", "Українська"), ("pl", "Polski")];

type Dict = HashMap<String, String>;

const EN: &str = include_str!("../assets/i18n/en.json");
const UK: &str = include_str!("../assets/i18n/uk.json");
const PL: &str = include_str!("../assets/i18n/pl.json");

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Raw JSON of a language (`ru` has none: the keys are the Russian text).
pub fn raw(lang: &str) -> Option<&'static str> {
    match lang {
        "en" => Some(EN),
        "uk" => Some(UK),
        "pl" => Some(PL),
        _ => None,
    }
}

fn dict(lang: &str) -> Option<&'static Dict> {
    static EN_D: OnceLock<Dict> = OnceLock::new();
    static UK_D: OnceLock<Dict> = OnceLock::new();
    static PL_D: OnceLock<Dict> = OnceLock::new();
    let (cell, json) = match lang {
        "en" => (&EN_D, EN),
        "uk" => (&UK_D, UK),
        "pl" => (&PL_D, PL),
        _ => return None,
    };
    Some(cell.get_or_init(|| serde_json::from_str(json).unwrap_or_default()))
}

pub fn supported(lang: &str) -> bool {
    LANGUAGES.iter().any(|l| l.0 == lang)
}

pub fn set_lang(lang: &str) {
    if let Some(i) = LANGUAGES.iter().position(|l| l.0 == lang) {
        CURRENT.store(i as u8, Ordering::Relaxed);
    }
}

pub fn lang() -> &'static str {
    LANGUAGES.get(CURRENT.load(Ordering::Relaxed) as usize).map_or("ru", |l| l.0)
}

/// Translate `ru` into the active language.
pub fn tr(ru: &str) -> String {
    tr_in(lang(), ru)
}

pub fn tr_in(lang: &str, ru: &str) -> String {
    dict(lang).and_then(|d| d.get(ru)).cloned().unwrap_or_else(|| ru.to_string())
}

/// Translate and substitute `{0}`, `{1}`, … with `args`.
pub fn trf(ru: &str, args: &[&dyn std::fmt::Display]) -> String {
    fill(&tr(ru), args)
}

pub fn fill(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut s = template.to_string();
    for (i, a) in args.iter().enumerate() {
        s = s.replace(&format!("{{{i}}}"), &a.to_string());
    }
    s
}

/// Language name in its own language, for the Settings selector.
pub fn language_names() -> Vec<(&'static str, &'static str)> {
    LANGUAGES.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(s: &str) -> Vec<String> {
        let mut v: Vec<String> = s.match_indices('{').filter_map(|(i, _)| s[i..].find('}').map(|j| s[i..=i + j].to_string())).filter(|p| p[1..p.len() - 1].chars().all(|c| c.is_ascii_digit())).collect();
        v.sort();
        v
    }

    #[test]
    fn every_dictionary_is_valid_complete_and_keeps_placeholders() {
        let en: Dict = serde_json::from_str(EN).unwrap();
        for (code, json) in [("uk", UK), ("pl", PL)] {
            let d: Dict = serde_json::from_str(json).unwrap();
            assert_eq!(d.len(), en.len(), "{code} has a different number of entries than en");
            for k in en.keys() {
                assert!(d.contains_key(k), "{code} lacks {k:?}");
            }
        }
        for (code, json) in [("en", EN), ("uk", UK), ("pl", PL)] {
            let d: Dict = serde_json::from_str(json).unwrap();
            for (k, v) in &d {
                assert!(!v.trim().is_empty(), "{code}: empty translation of {k:?}");
                assert_eq!(placeholders(k), placeholders(v), "{code}: placeholders differ in {k:?}");
            }
        }
    }

    #[test]
    fn translation_follows_language_and_falls_back_to_russian() {
        assert_eq!(tr_in("ru", "Сохранить"), "Сохранить");
        assert_eq!(tr_in("en", "Сохранить"), "Save");
        assert_eq!(tr_in("pl", "Сохранить"), "Zapisz");
        assert_eq!(tr_in("uk", "Сохранить"), "Зберегти");
        assert_eq!(tr_in("en", "нет такого ключа"), "нет такого ключа");
        assert_eq!(fill("Выбрано: {0} из {1}", &[&3, &10]), "Выбрано: 3 из 10");
        set_lang("zz");
        assert_eq!(lang(), "ru");
    }
}
