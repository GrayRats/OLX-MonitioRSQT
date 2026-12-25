//! Localisation guard. Russian source text is the dictionary key, so:
//!  * every Russian literal in the program code and in `Main.qml` must have an English, Ukrainian and Polish
//!    translation (otherwise the interface would show Russian in another language),
//!  * the three dictionaries must have exactly the same keys,
//!  * no dictionary entry may be an orphan nobody uses (stale after a rewording).
//!
//! Model-facing prompts and test samples are not interface text and are listed in `NOT_INTERFACE`.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const NOT_INTERFACE: &[&str] = &[
    "Данные объявления (JSON)", "Объявления для сравнения (JSON)", "Тестовое объявление", "Продаю горный", "Алматы", "Краткий вывод на русском",
    "Преимущества, по-русски", "Риски, по-русски", "Возможные скрытые", "Ты помогаешь", "польский", "украинский или русский", "румынский", "болгарский",
    "португальский", "русский или казахский", "узбекский или русский", "местный язык площадки", "английском", "украинском", "польском", "русском",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn is_cyr(c: char) -> bool {
    ('\u{0400}'..='\u{04FF}').contains(&c)
}

/// String literals (with escapes resolved) that contain Cyrillic, comments removed.
fn cyrillic_literals(src: &str) -> Vec<String> {
    let mut code = String::new();
    for line in src.lines() {
        // a `//` inside a string is rare here; comments in this code base start a line or follow code after a space
        let cut = line.find(" //").or_else(|| line.trim_start().starts_with("//").then_some(0));
        code.push_str(&line[..cut.unwrap_or(line.len())]);
        code.push('\n');
    }
    let mut out = vec![];
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' && chars.peek() == Some(&'"') {
            chars.next(); // the char literal '"'
            chars.next();
            continue;
        }
        if c != '"' {
            continue;
        }
        let mut lit = String::new();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') => lit.push('\n'),
                    Some('t') => lit.push('\t'),
                    Some(o) => lit.push(o),
                    None => break,
                },
                '"' => break,
                _ => lit.push(c),
            }
        }
        if lit.chars().any(is_cyr) {
            out.push(lit);
        }
    }
    out
}

fn dict(name: &str) -> BTreeMap<String, String> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/i18n").join(format!("{name}.json"));
    serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
}

fn interface_literals() -> BTreeSet<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![];
    rust_files(&root, &mut files);
    let mut set = BTreeSet::new();
    for f in files {
        if f.ends_with("i18n.rs") {
            continue;
        }
        let s = fs::read_to_string(&f).unwrap();
        let body = s.split("#[cfg(test)]").next().unwrap();
        set.extend(cyrillic_literals(body));
    }
    set.extend(cyrillic_literals(&fs::read_to_string(root.join("Main.qml")).unwrap()));
    set.retain(|l| !NOT_INTERFACE.iter().any(|p| l.starts_with(p)) && !l.starts_with("Ты помогаешь") && !l.contains("Игнорируй") && !l.contains("Структура ответа"));
    set
}

#[test]
fn every_russian_interface_literal_is_translated() {
    let (en, uk, pl) = (dict("en"), dict("uk"), dict("pl"));
    let mut missing = vec![];
    for lit in interface_literals() {
        for (n, d) in [("en", &en), ("uk", &uk), ("pl", &pl)] {
            if !d.contains_key(&lit) {
                missing.push(format!("{n}: {lit:?}"));
            }
        }
    }
    assert!(missing.is_empty(), "untranslated interface text:\n{}", missing.join("\n"));
}

#[test]
fn dictionaries_have_identical_keys_and_no_orphans() {
    let (en, uk, pl) = (dict("en"), dict("uk"), dict("pl"));
    let keys: BTreeSet<_> = en.keys().cloned().collect();
    assert_eq!(keys, uk.keys().cloned().collect(), "en and uk differ");
    assert_eq!(keys, pl.keys().cloned().collect(), "en and pl differ");
    let used = interface_literals();
    let orphans: Vec<_> = keys.iter().filter(|k| !used.contains(*k)).collect();
    assert!(orphans.is_empty(), "dictionary entries nobody uses: {orphans:?}");
}

#[test]
fn translations_are_not_left_in_russian() {
    for n in ["en", "uk", "pl"] {
        let d = dict(n);
        let bad: Vec<_> = d.iter().filter(|(k, v)| n == "en" && v.chars().any(is_cyr) && k != v).map(|(k, _)| k.clone()).collect();
        assert!(bad.is_empty(), "{n}: Cyrillic left in English text: {bad:?}");
        if n != "uk" {
            // Polish and English must not contain Ukrainian/Russian-only letters
            let bad: Vec<_> = d.iter().filter(|(_, v)| v.chars().any(|c| "ёыэъїєґі".contains(c))).map(|(k, _)| k.clone()).collect();
            assert!(bad.is_empty(), "{n}: Cyrillic letters in {bad:?}");
        }
    }
}
