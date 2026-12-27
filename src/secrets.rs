//! Masking of confidential values (API keys, bot tokens, passwords, credentials in URLs) in any text that
//! is shown in the GUI, stored in the diagnostics history, logged or exported. Pure functions, std only.
//! The pattern helpers were written as separate small units; [`mask`] applies them in a fixed order.

/// Replacement for a secret.
pub const MASK: &str = "***";

/// Mask `sk-…` style API keys (`sk-`, `sk-proj-`, `sk-ant-`): "sk-" + at least 16 key characters → "sk-***".
pub fn mask_sk_keys(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let is_key = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let boundary = i == 0 || !(chars[i - 1].is_ascii_alphanumeric() || chars[i - 1] == '_');
        if boundary && chars[i..].starts_with(&['s', 'k', '-']) {
            let mut j = i + 3;
            while j < chars.len() && is_key(chars[j]) {
                j += 1;
            }
            if j - (i + 3) >= 16 {
                out.push_str("sk-***");
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Mask every kind of secret the patterns know. Text without secrets is returned unchanged.
pub fn mask(text: &str) -> String {
    let t = mask_url_credentials(text);
    let t = mask_telegram_tokens(&t);
    let t = mask_sk_keys(&t);
    let t = mask_headers(&t);
    let t = mask_bearer(&t);
    mask_kv(&t)
}

/// Replace exactly known secrets (length ≥ 4, longest first), then apply the generic patterns.
pub fn mask_with(text: &str, known: &[&str]) -> String {
    let mut ks: Vec<&str> = known.iter().copied().filter(|k| k.chars().count() >= 4).collect();
    ks.sort_by_key(|k| std::cmp::Reverse(k.len()));
    let mut t = text.to_string();
    for k in ks {
        t = t.replace(k, MASK);
    }
    mask(&t)
}

/// Mask Telegram bot tokens in `text`: "<digits>:<secret>" becomes "<digits>:***".
pub fn mask_telegram_tokens(text: &str) -> String {
    let cs: Vec<(usize, char)> = text.char_indices().collect();
    let n = cs.len();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0usize; // end of the already-copied prefix in `text`
    let mut i = 0usize;
    while i < n {
        let c = cs[i].1;
        // Digit run, maximal on the left (not preceded by another ASCII digit).
        if c.is_ascii_digit() && (i == 0 || !cs[i - 1].1.is_ascii_digit()) {
            let mut j = i;
            while j < n && cs[j].1.is_ascii_digit() {
                j += 1;
            }
            let run = j - i;
            if (6..=12).contains(&run) && j < n && cs[j].1 == ':' {
                // Collect up to 50 secret characters after the colon.
                let start = j + 1;
                let mut k = start;
                while k < n && k - start < 50 {
                    let ch = cs[k].1;
                    if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                        k += 1;
                    } else {
                        break;
                    }
                }
                if k - start >= 30 {
                    // Copy digits + colon, then the mask.
                    let digits_end = cs[j - 1].0 + cs[j - 1].1.len_utf8();
                    out.push_str(&text[copied..cs[i].0]);
                    out.push_str(&text[cs[i].0..digits_end]);
                    out.push(':');
                    out.push_str("***");
                    copied = if k > start {
                        cs[k - 1].0 + cs[k - 1].1.len_utf8()
                    } else {
                        digits_end
                    };
                    i = k;
                    continue;
                }
            }
        }
        i += 1;
    }
    out.push_str(&text[copied..]);
    out
}

/// Mask the value of secret-looking `key=value` / `key: value` / `"key": "value"` pairs.
pub fn mask_kv(text: &str) -> String {
    const KEYS: [&str; 11] = [
        "api_key", "apikey", "api-key", "key", "token", "access_token", "secret",
        "client_secret", "password", "passwd", "pwd",
    ];

    fn is_stop(c: char) -> bool {
        matches!(c, '&' | '"' | '\'' | ',' | '}' | ')') || c.is_whitespace()
    }

    /// If a secret-looking pair starts exactly at `start`, return the range of
    /// its value (which the caller replaces with "***"). Otherwise `None`.
    fn match_at(chars: &[char], start: usize, keys: &[&str]) -> Option<(usize, usize)> {
        for &key in keys {
            let kb = key.as_bytes();
            if chars.len() < start + kb.len() {
                continue;
            }
            // ASCII case-insensitive key comparison on char-boundary slices.
            let mut matches = true;
            for (j, &b) in kb.iter().enumerate() {
                let c = chars[start + j];
                if !c.is_ascii() || !(c as u8).eq_ignore_ascii_case(&b) {
                    matches = false;
                    break;
                }
            }
            if !matches {
                continue;
            }
            let mut j = start + kb.len();
            // Optional closing quote.
            if j < chars.len() && (chars[j] == '"' || chars[j] == '\'') {
                j += 1;
            }
            // Optional spaces.
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            // Exactly one separator '=' or ':'.
            if j >= chars.len() || (chars[j] != '=' && chars[j] != ':') {
                continue;
            }
            j += 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            // Optional opening quote.
            if j < chars.len() && (chars[j] == '"' || chars[j] == '\'') {
                j += 1;
            }
            // Value: run of chars up to the first stop char, must be non-empty.
            let vstart = j;
            while j < chars.len() && !is_stop(chars[j]) {
                j += 1;
            }
            if j == vstart {
                continue; // empty value -> not masked
            }
            if chars[vstart..j] == ['*'; 3] {
                continue; // already "***" -> leave alone
            }
            return Some((vstart, j));
        }
        None
    }

    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        // Whole-word rule: char before the key must be absent or not
        // ASCII letter/digit/underscore.
        let prev_ok = i == 0 || !(chars[i - 1].is_ascii_alphanumeric() || chars[i - 1] == '_');
        if prev_ok && chars[i].is_ascii_alphabetic() && let Some((vstart, vend)) = match_at(&chars, i, &KEYS) {
            out.extend(&chars[i..vstart]);
            out.push_str("***");
            i = vend;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Replace tokens after the word Bearer with ***.
pub fn mask_bearer(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if lower[i..].starts_with("bearer") {
            // Must not be preceded by an ASCII letter or digit.
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let mut j = i + 6;
            let mut spaces = 0usize;
            while j < bytes.len() && bytes[j] == b' ' {
                spaces += 1;
                j += 1;
            }
            let token_ok = prev_ok
                && spaces > 0
                && j < bytes.len()
                && !bytes[j].is_ascii_whitespace()
                && bytes[j] != b'"'
                && bytes[j] != b'\'';
            if token_ok {
                let start = j;
                while j < bytes.len()
                    && !bytes[j].is_ascii_whitespace()
                    && bytes[j] != b'"'
                    && bytes[j] != b'\''
                {
                    j += 1;
                }
                out.push_str(&text[i..start]); // keeps "Bearer" casing and the spaces
                out.push_str("***");
                i = j;
                continue;
            }
        }
        // Copy one UTF-8 char at a time.
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_header_line(line_body: &str) -> bool {
    let trimmed = line_body.trim_start();
    const NAMES: [&str; 3] = ["authorization:", "proxy-authorization:", "x-api-key:"];
    let lowered = trimmed.to_ascii_lowercase();
    NAMES.iter().any(|n| lowered.starts_with(n))
}

/// Replace the value of Authorization / Proxy-Authorization / X-Api-Key header lines with ***.
pub fn mask_headers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for chunk in text.split_inclusive('\n') {
        let (body, eol): (&str, &str) = match chunk.strip_suffix('\n') {
            Some(b) => match b.strip_suffix('\r') {
                Some(b2) => (b2, "\r\n"),
                None => (b, "\n"),
            },
            None => (chunk, ""),
        };
        if is_header_line(body) {
            let colon = body.find(':').unwrap();
            let mut v = colon + 1;
            while v < body.len() && body.as_bytes()[v] == b' ' {
                v += 1;
            }
            out.push_str(&body[..v]);
            out.push_str("***");
            out.push_str(eol);
        } else {
            out.push_str(chunk);
        }
    }
    out
}

/// Replace the password in scheme://user:password@host with ***.
pub fn mask_url_credentials(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        if b[i..].starts_with(b"://") {
            let auth_start = i + 3;
            let mut j = auth_start;
            while j < b.len()
                && b[j] != b'/'
                && b[j] != b'?'
                && b[j] != b'#'
                && !(b[j] as char).is_ascii_whitespace()
            {
                j += 1;
            }
            if let Some(at) = text[auth_start..j].rfind('@') {
                let userinfo = &text[auth_start..auth_start + at];
                if let Some(colon) = userinfo.find(':') {
                    let keep_until = auth_start + colon + 1; // through the first ':'
                    out.push_str(&text[last..keep_until]);
                    out.push_str("***");
                    last = auth_start + at; // resume at the '@'
                    i = j;
                    continue;
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TG: &str = "1234567890:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    #[test]
    fn sk_keys() {
        assert_eq!(mask_sk_keys("key sk-abcdefghijklmnopqrstuv end"), "key sk-*** end");
        assert_eq!(mask_sk_keys("sk-proj-abcdefghijklmnop_QRSTUV"), "sk-***");
        assert_eq!(mask_sk_keys("sk-short and task-abcdefghijklmnopqrstuv"), "sk-short and task-abcdefghijklmnopqrstuv");
    }

    #[test]
    fn everything_at_once_is_masked_and_idempotent() {
        let text = format!(
            "Ошибка {TG} в https://api.telegram.org/bot{TG}/sendMessage\nAuthorization: Bearer sk-abcdefghijklmnopqrstuv\nGET /m?key=abc123&x=1 {{\"api_key\": \"zzz\"}} password=hunter2 postgres://u:pw@h/db"
        );
        let m = mask(&text);
        for secret in ["AAAAAAAAAAAAAAAA", "abcdefghijklmnop", "abc123", "zzz", "hunter2", ":pw@"] {
            assert!(!m.contains(secret), "{secret} leaked: {m}");
        }
        assert!(m.contains("Ошибка") && m.contains("x=1") && m.contains("1234567890:***"), "{m}");
        assert_eq!(mask(&m), m, "idempotent");
    }

    #[test]
    fn plain_text_is_untouched() {
        for t in ["", "Привет, мир", "monkey=1 time 12:30:45 status: ok", "https://example.com/a?b=c", "max_tokens=2048"] {
            assert_eq!(mask(t), t);
        }
    }

    #[test]
    fn known_secrets_are_replaced_exactly() {
        assert_eq!(mask_with("failed with hunter22xyz here", &["hunter22xyz"]), "failed with *** here");
        assert_eq!(mask_with("abc stays", &["abc"]), "abc stays", "shorter than 4 characters is ignored");
        assert_eq!(mask_with("a hunter22 and hunter22xyz", &["hunter22", "hunter22xyz"]), "a *** and ***", "longest first");
    }
}

#[cfg(test)]
mod tests_tg {
    use super::mask_telegram_tokens;

    #[test]
    fn basic_token() {
        assert_eq!(
            mask_telegram_tokens("token 1234567890:AAExample-Synthetic_Tokenxxxxxxxxxx ok"),
            "token 1234567890:*** ok"
        );
    }

    #[test]
    fn token_in_url_preceded_by_letter() {
        assert_eq!(
            mask_telegram_tokens("https://api.telegram.org/bot1234567890:AAExample-Synthetic_Tokenxxxxxxxxxx/sendMessage"),
            "https://api.telegram.org/bot1234567890:***/sendMessage"
        );
    }

    #[test]
    fn unchanged_examples() {
        assert_eq!(mask_telegram_tokens("12345:abc"), "12345:abc");
        assert_eq!(mask_telegram_tokens("time 12:30:45"), "time 12:30:45");
    }

    #[test]
    fn cyrillic_text() {
        assert_eq!(
            mask_telegram_tokens("Ошибка 1234567890:AAExample-Synthetic_Tokenxxxxxxxxxx конец"),
            "Ошибка 1234567890:*** конец"
        );
    }

    #[test]
    fn too_short_secret_unchanged() {
        assert_eq!(mask_telegram_tokens("123456:shortsecret"), "123456:shortsecret");
        // 13-digit run: no 6..=12-digit maximal run inside it.
        assert_eq!(
            mask_telegram_tokens("12345678901234:AAExample-Synthetic_Tokenxxxxxxxxxx"),
            "12345678901234:AAExample-Synthetic_Tokenxxxxxxxxxx"
        );
    }

    #[test]
    fn idempotent() {
        let once = mask_telegram_tokens("https://api.telegram.org/bot1234567890:AAExample-Synthetic_Tokenxxxxxxxxxx/sendMessage");
        let twice = mask_telegram_tokens(&once);
        assert_eq!(once, twice);
    }
}
#[cfg(test)]
mod tests_kv {
    use super::mask_kv;

    #[test]
    fn url_query() {
        assert_eq!(mask_kv("GET /x?key=abc123&x=1"), "GET /x?key=***&x=1");
    }

    #[test]
    fn json_pair() {
        assert_eq!(
            mask_kv("{\"api_key\": \"abc\", \"n\": 1}"),
            "{\"api_key\": \"***\", \"n\": 1}"
        );
    }

    #[test]
    fn password_word() {
        assert_eq!(mask_kv("password=hunter2 next"), "password=*** next");
    }

    #[test]
    fn multibyte_text_is_safe() {
        assert_eq!(mask_kv("Ошибка: token=abc123 неверный"), "Ошибка: token=*** неверный");
    }

    #[test]
    fn non_whole_word_keys_are_untouched() {
        assert_eq!(mask_kv("monkey=1"), "monkey=1");
        assert_eq!(mask_kv("mykey=1"), "mykey=1");
        assert_eq!(mask_kv("my_key=1"), "my_key=1");
        assert_eq!(mask_kv("mykey1"), "mykey1");
    }

    #[test]
    fn bare_key_or_empty_value_untouched() {
        assert_eq!(mask_kv("key"), "key");
        assert_eq!(mask_kv("key="), "key=");
        assert_eq!(mask_kv("key:"), "key:");
    }

    #[test]
    fn key_before_question_mark_masks() {
        assert_eq!(mask_kv("?key=1"), "?key=***");
        assert_eq!(mask_kv(" key=1"), " key=***");
        assert_eq!(mask_kv("\"key\"=\"v\""), "\"key\"=\"***\"");
    }

    #[test]
    fn masks_arbitrary_word_after_separator() {
        assert_eq!(mask_kv("the key: is lost"), "the key: *** lost");
    }

    #[test]
    fn case_insensitive_and_repeated() {
        assert_eq!(mask_kv("Key=Value&PASSWORD=x"), "Key=***&PASSWORD=***");
        assert_eq!(mask_kv("API-KEY: 'top secret'"), "API-KEY: '*** secret'");
        assert_eq!(mask_kv("client_secret=abc,access_token: 9"), "client_secret=***,access_token: ***");
        assert_eq!(mask_kv("pwd: xyz,passwd=1; secret: s}"), "pwd: ***,passwd=*** secret: ***}");
    }

    #[test]
    fn already_masked_untouched() {
        assert_eq!(mask_kv("key=***"), "key=***");
        assert_eq!(mask_kv("token=\"***\""), "token=\"***\"");
    }

    #[test]
    fn idempotent() {
        for s in [
            "GET /x?key=abc123&x=1",
            "{\"api_key\": \"abc\", \"n\": 1}",
            "Ошибка: token=abc123 неверный",
            "Key=Value&PASSWORD=x",
            "monkey=1 mykey=1",
            "password=hunter2 next",
        ] {
            let once = mask_kv(s);
            assert_eq!(mask_kv(&once), once, "not idempotent for {s:?}");
        }
    }
}
#[cfg(test)]
mod tests_hdr {
    use super::*;

    #[test]
    fn bearer_basic() {
        assert_eq!(
            mask_bearer("Authorization: Bearer abc.def-123"),
            "Authorization: Bearer ***"
        );
    }

    #[test]
    fn bearer_lowercase() {
        assert_eq!(mask_bearer("bearer xyz"), "bearer ***");
    }

    #[test]
    fn bearer_word_still_masks_following_token() {
        assert_eq!(mask_bearer("no bearer here"), "no bearer ***");
    }

    #[test]
    fn bearer_already_masked_stays() {
        assert_eq!(mask_bearer("Bearer abc"), "Bearer ***");
        assert_eq!(mask_bearer("Bearer   tok\"x"), "Bearer   ***\"x");
        assert_eq!(mask_bearer("Bearer ***"), "Bearer ***");
    }

    #[test]
    fn bearer_edge_cases() {
        assert_eq!(mask_bearer("Bearer"), "Bearer");
        assert_eq!(mask_bearer("Bearer   "), "Bearer   ");
        assert_eq!(mask_bearer("myBearer xyz"), "myBearer xyz");
        assert_eq!(mask_bearer("Bearer 'quoted' x"), "Bearer 'quoted' x");
    }

    #[test]
    fn headers_basic() {
        assert_eq!(
            mask_headers("Authorization: Basic dXNlcjpwYXNz"),
            "Authorization: ***"
        );
        assert_eq!(mask_headers("x-api-key:   k1"), "x-api-key:   ***");
        assert_eq!(
            mask_headers("PROXY-Authorization: Bearer tok\nother: line"),
            "PROXY-Authorization: ***\nother: line"
        );
    }

    #[test]
    fn headers_preserve_other_lines_and_endings() {
        let src = "GET /x HTTP/1.1\r\nauthorization: token\r\ncontent-type: a/b\n";
        assert_eq!(
            mask_headers(src),
            "GET /x HTTP/1.1\r\nauthorization: ***\r\ncontent-type: a/b\n"
        );
    }

    #[test]
    fn url_credentials() {
        assert_eq!(
            mask_url_credentials("postgres://user:secret@host:5432/db"),
            "postgres://user:***@host:5432/db"
        );
        assert_eq!(
            mask_url_credentials("https://user@host/x"),
            "https://user@host/x"
        );
        assert_eq!(
            mask_url_credentials("http://host/a@b"),
            "http://host/a@b"
        );
        assert_eq!(
            mask_url_credentials("https://a@b:pw@example.com/p?q=1#f"),
            "https://a@b:***@example.com/p?q=1#f"
        );
    }

    #[test]
    fn multibyte_no_panic_and_unchanged() {
        let src = "Керель пшшш —Bearer— абц";
        assert_eq!(mask_bearer(src), "Керель пшшш —Bearer— абц");
        assert_eq!(mask_headers(src), src);
        assert_eq!(mask_url_credentials(src), src);
        assert_eq!(
            mask_bearer("БерерBearer abc"),
            "БерерBearer ***" // preceded by Cyrillic 'р', not an ASCII letter/digit
        );
    }

    #[test]
    fn idempotent() {
        let cases = [
            "Authorization: Bearer abc.def-123",
            "proxy-authorization: Basic zz",
            "scheme://user:pass@host:1/p",
        ];
        for c in cases {
            let once = {
                let a = mask_bearer(c);
                let b = mask_headers(&a);
                mask_url_credentials(&b)
            };
            let twice = {
                let a = mask_bearer(&once);
                let b = mask_headers(&a);
                mask_url_credentials(&b)
            };
            assert_eq!(once, twice, "not idempotent for {c}");
        }
    }
}