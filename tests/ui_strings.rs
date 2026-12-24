//! Guard for the Russian-only requirement: every user-facing error message (`bail!`, `anyhow!`,
//! `#[error]`, `SendError::Api`) must contain Russian text. Test modules are skipped.
use std::fs;
use std::path::Path;

/// Product/protocol names that may stand alone in a message.
const BRANDS: &[&str] = &["OLX", "Telegram", "MCP", "AI", "XLSX", "Ollama", "HTTP", "JSON", "URL", "ID", "TOML", "API", "SQLite"];

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// First string literal in `s` (handles `\"` escapes), without quotes.
fn first_literal(s: &str) -> Option<String> {
    let start = s.find('"')? + 1;
    let mut out = String::new();
    let mut esc = false;
    for c in s[start..].chars() {
        match (esc, c) {
            (true, _) => {
                out.push(c);
                esc = false;
            }
            (false, '\\') => esc = true,
            (false, '"') => return Some(out),
            _ => out.push(c),
        }
    }
    None
}

/// Does the literal say anything in a language other than Russian?
fn needs_russian(lit: &str) -> bool {
    if lit.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c)) {
        return false;
    }
    // drop `{placeholders}`, brand names, punctuation; anything alphabetic left is English prose
    let mut rest = String::new();
    let mut depth = 0;
    for c in lit.chars() {
        match c {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => rest.push(c),
            _ => {}
        }
    }
    let rest = rest.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty() && !BRANDS.contains(w)).collect::<Vec<_>>();
    !rest.is_empty()
}

#[test]
fn user_facing_errors_are_russian() {
    let mut files = vec![];
    rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    assert!(files.len() > 15, "scanner found only {} files", files.len());
    let mut offenders = vec![];
    for f in files {
        let src = fs::read_to_string(&f).unwrap();
        let body = src.split("#[cfg(test)]").next().unwrap();
        let lines: Vec<&str> = body.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            if l.trim_start().starts_with("//") || !["bail!(", "anyhow!(", "#[error(", "SendError::Api("].iter().any(|m| l.contains(m)) {
                continue;
            }
            // the literal may start on the next line (`bail!(\n "…"`)
            let window = format!("{} {}", l, lines.get(i + 1).copied().unwrap_or(""));
            let after = ["bail!(", "anyhow!(", "#[error(", "SendError::Api("].iter().filter_map(|m| window.find(m).map(|p| &window[p..])).next().unwrap();
            // only a literal passed directly as the message counts (not a JSON key inside a helper call)
            let arg = after.split_once('(').map(|x| x.1.trim_start()).unwrap_or("");
            if !arg.starts_with('"') {
                continue;
            }
            if let Some(lit) = first_literal(after)
                && needs_russian(&lit)
            {
                offenders.push(format!("{}:{}: {lit}", f.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().display(), i + 1));
            }
        }
    }
    assert!(offenders.is_empty(), "user-facing messages without Russian text:\n{}", offenders.join("\n"));
}

#[test]
fn the_scanner_itself_works() {
    assert!(needs_russian("request failed: {}"));
    assert!(needs_russian("unsupported domain {domain}"));
    assert!(!needs_russian("не удалось: {e}"));
    assert!(!needs_russian("OLX: {}"));
    assert!(!needs_russian("{e}"));
    assert!(!needs_russian("Telegram: {0}"));
    assert_eq!(first_literal(r#"bail!("a \"b\" c", x)"#).as_deref(), Some("a \"b\" c"));
}

/// Words that mix Cyrillic and Latin letters ("настройSettings") are the fingerprint of a garbled
/// machine-written string. Legitimate mixes (brands) are separated by a hyphen or space.
fn mixed_script_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphabetic())
        .filter(|w| {
            let cyr = w.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c));
            let lat = w.chars().any(|c| c.is_ascii_alphabetic());
            cyr && lat
        })
        .map(String::from)
        .collect()
}

#[test]
fn qml_text_has_no_garbled_mixed_script_words() {
    let qml = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/Main.qml")).unwrap();
    let bad = mixed_script_words(&qml);
    assert!(bad.is_empty(), "garbled words in Main.qml: {bad:?}");
    // the detector itself
    assert_eq!(mixed_script_words("Изображения отключены в настройSettings, AI-анализ, Excel (*.xlsx)"), vec!["настройSettings"]);
    assert!(mixed_script_words("Telegram (боты и чаты) · XLSX · QT_SCALE_FACTOR").is_empty());
}
