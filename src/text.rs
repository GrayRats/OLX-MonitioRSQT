//! Language-aware text comparison for the markets we serve (Polish, Romanian, Ukrainian, Russian,
//! Bulgarian, Portuguese, Uzbek/Kazakh in Latin or Cyrillic). People type "lodz" for "Łódź" and
//! "stricat" for "stricată"; matching must not depend on case or diacritics.

/// Lower-case and strip diacritics: `Łódź` → `lodz`, `Stricată` → `stricata`, `Ёлка` → `елка`.
/// Cyrillic letters are otherwise left alone (Ukrainian «і/ї/є» and Russian «и/е» are different letters).
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ą' | 'ă' | 'â' | 'á' | 'à' | 'ä' | 'ã' | 'å' => out.push('a'),
            'ć' | 'č' | 'ç' => out.push('c'),
            'ď' => out.push('d'),
            'ę' | 'é' | 'è' | 'ê' | 'ë' | 'ě' => out.push('e'),
            'î' | 'í' | 'ï' | 'ì' => out.push('i'),
            'ł' => out.push('l'),
            'ń' | 'ñ' | 'ň' => out.push('n'),
            'ó' | 'ô' | 'ö' | 'ő' | 'ò' | 'õ' => out.push('o'),
            'ř' => out.push('r'),
            'ś' | 'š' | 'ș' | 'ş' => out.push('s'),
            'ț' | 'ţ' | 'ť' => out.push('t'),
            'ú' | 'ü' | 'ű' | 'ů' | 'ù' => out.push('u'),
            'ý' => out.push('y'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'ß' => out.push_str("ss"),
            'ё' => out.push('е'),
            'ґ' => out.push('г'),
            '\u{0301}' | '\u{0300}' | '\u{0306}' | '\u{0308}' | '\u{0323}' | '\u{0327}' | '\u{0328}' | '\u{030C}' | '\u{0302}' | '\u{030B}' => {} // combining marks of decomposed text
            c => out.push(c),
        }
    }
    out
}

/// The phrases of a comma-separated list: spaces tidied, empty ones and repeats (whatever the case) dropped.
pub fn split_phrases(s: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for part in s.split(',') {
        let phrase = part.split_whitespace().collect::<Vec<_>>().join(" ");
        if phrase.is_empty() {
            continue;
        }
        if seen.insert(phrase.to_lowercase()) {
            out.push(phrase);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::fold;

    #[test]
    fn markets_languages_fold_as_people_type_them() {
        // Polish, Romanian (both cedilla and comma forms), Czech/Slovak-like, German, Portuguese
        for (a, b) in [("Łódź", "lodz"), ("Kraków", "krakow"), ("Gdańsk", "gdansk"), ("ŻÓŁĆ", "zolc"), ("Stricată", "stricata"), ("București", "bucuresti"), ("Ștefan", "stefan"), ("Țară", "tara"), ("Cluj-Napoca ş", "cluj-napoca s"), ("São Paulo", "sao paulo"), ("Straße", "strasse")] {
            assert_eq!(fold(a), b, "{a}");
        }
        // Cyrillic: only ё/ґ are folded, letters that carry meaning stay
        assert_eq!(fold("Ёлка ГРУШІ ґанок"), "елка груші ганок");
        assert_ne!(fold("київ"), fold("киев"), "different spellings are different words");
        // ASCII is only lower-cased, folding is idempotent
        assert_eq!(fold("iPhone 12 PRO"), "iphone 12 pro");
        assert_eq!(fold(&fold("Łódź")), fold("Łódź"));
        // decomposed input (a + combining ogonek) behaves like precomposed
        assert_eq!(fold("a\u{0328}"), "a");
    }
}

#[cfg(test)]
mod phrase_tests {
    use super::split_phrases;

    #[test]
    fn splits_and_trims() {
        assert_eq!(split_phrases("a ,  b "), vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn collapses_inner_whitespace() {
        assert_eq!(split_phrases("hello   world\t there"), vec!["hello world there".to_string()]);
    }

    #[test]
    fn drops_empty_phrases() {
        assert_eq!(split_phrases(" , ,,a,, "), vec!["a".to_string()]);
    }

    #[test]
    fn dedupes_case_insensitively_keeping_first() {
        assert_eq!(split_phrases("Apple, apple, APPLE, banana"), vec!["Apple".to_string(), "banana".to_string()]);
    }

    #[test]
    fn dedupes_cyrillic() {
        assert_eq!(split_phrases("тест, Тест"), vec!["тест".to_string()]);
    }
}
