//! Безопасный разбор состояния Nuxt 2 (`window.__NUXT__=(function(a,b){return {...}}(1,2))`).
//!
//! JavaScript не исполняется: разбираются только литералы, а параметры функции
//! подставляются значениями аргументов вызова.

use serde_json::{Map, Number, Value};
use std::collections::HashMap;

const MAX_INPUT: usize = 32 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

/// Разобрать скрипт состояния в JSON.
pub fn parse_nuxt(script: &str) -> Result<Value, String> {
    if script.len() > MAX_INPUT {
        return Err("input too large".into());
    }
    let mut p = Parser { s: script.as_bytes(), i: 0, params: HashMap::new(), args: Vec::new(), skipping: false };
    p.ws()?;
    p.eat_prefix();
    p.ws()?;
    let paren = p.peek() == Some(b'(');
    if paren {
        p.i += 1;
        p.ws()?;
    }
    if p.starts_with(b"function") {
        let v = p.function(paren)?;
        p.ws()?;
        p.eat(b';');
        p.ws()?;
        if p.i != p.s.len() {
            return Err(format!("trailing garbage at byte {}", p.i));
        }
        return Ok(v);
    }
    // простой литерал (возможно в скобках)
    let v = p.value(0)?;
    p.ws()?;
    if paren {
        p.expect(b')')?;
        p.ws()?;
    }
    p.eat(b';');
    p.ws()?;
    if p.i != p.s.len() {
        return Err(format!("trailing garbage at byte {}", p.i));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    params: HashMap<&'a str, usize>,
    args: Vec<Value>,
    /// Режим пропуска тела: идентификаторы не проверяются (аргументы ещё неизвестны).
    skipping: bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn starts_with(&self, t: &[u8]) -> bool {
        self.s[self.i..].starts_with(t)
    }
    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, c: u8) -> Result<(), String> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(format!("unexpected character at byte {} (expected '{}')", self.i, c as char))
        }
    }
    fn eat_prefix(&mut self) {
        let t = b"window.__NUXT__";
        if self.starts_with(t) {
            let save = self.i;
            self.i += t.len();
            let _ = self.ws();
            if !self.eat(b'=') {
                self.i = save;
            }
        }
    }

    /// Пробелы и комментарии.
    fn ws(&mut self) -> Result<(), String> {
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\r' | b'\n') => self.i += 1,
                Some(b'/') if self.s.get(self.i + 1) == Some(&b'/') => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.i += 1;
                    }
                }
                Some(b'/') if self.s.get(self.i + 1) == Some(&b'*') => {
                    let rest = &self.s[self.i + 2..];
                    match rest.windows(2).position(|w| w == b"*/") {
                        Some(p) => self.i += p + 4,
                        None => return Err("unterminated comment".into()),
                    }
                }
                // BOM / неразрывный пробел (UTF-8) не ожидаем: это ошибка символа
                _ => return Ok(()),
            }
        }
    }

    fn ident(&mut self) -> Option<&'a str> {
        let st = self.i;
        while let Some(c) = self.peek() {
            let ok = c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
            if !ok || (self.i == st && c.is_ascii_digit()) {
                break;
            }
            self.i += 1;
        }
        if self.i == st {
            None
        } else {
            // только ASCII, срез безопасен
            std::str::from_utf8(&self.s[st..self.i]).ok()
        }
    }

    /// `function(P...){return EXPR}(A...)`, при `paren` ожидается закрывающая скобка
    /// либо до, либо после вызова.
    fn function(&mut self, paren: bool) -> Result<Value, String> {
        self.i += "function".len();
        self.ws()?;
        // необязательное имя функции
        if self.peek() != Some(b'(') {
            self.ident();
            self.ws()?;
        }
        self.expect(b'(')?;
        let mut names: Vec<&'a str> = Vec::new();
        loop {
            self.ws()?;
            if self.eat(b')') {
                break;
            }
            let n = self.ident().ok_or_else(|| format!("unexpected character at byte {}", self.i))?;
            names.push(n);
            self.ws()?;
            if self.eat(b',') {
                continue;
            }
            self.expect(b')')?;
            break;
        }
        self.ws()?;
        self.expect(b'{')?;
        self.ws()?;
        // объекты, на которые в состоянии несколько ссылок, заполняются до `return`: `a.key=1;a["b"]=c;`
        let prelude = self.i;
        while !self.starts_with(b"return") {
            self.assignment(false)?;
        }
        self.i += "return".len();
        // тело запоминаем: аргументы идут позже, поэтому сначала пропускаем выражение
        let body_start = self.i;
        self.skip_value()?;
        let body_end = self.i;
        self.ws()?;
        self.eat(b';');
        self.ws()?;
        self.expect(b'}')?;
        self.ws()?;
        // `(function(){...})(args)` — скобка закрывается до вызова
        let closed_before = paren && self.eat(b')');
        self.ws()?;
        self.expect(b'(')?;
        let mut args = Vec::with_capacity(names.len());
        loop {
            self.ws()?;
            if self.eat(b')') {
                break;
            }
            // для подставляемых аргументов параметры недоступны
            args.push(self.value(0)?);
            self.ws()?;
            if self.eat(b',') {
                continue;
            }
            self.expect(b')')?;
            break;
        }
        self.ws()?;
        if paren && !closed_before {
            self.expect(b')')?;
        }
        self.params = names.iter().enumerate().map(|(i, n)| (*n, i)).collect();
        // лишние аргументы игнорируются, недостающие — null
        args.resize(names.len(), Value::Null);
        self.args = args;
        let end = self.i;
        // второй проход нужен, если объект вложен в другой раньше, чем заполнен сам
        for _ in 0..2 {
            self.i = prelude;
            self.ws()?;
            while !self.starts_with(b"return") {
                self.assignment(true)?;
            }
        }
        self.i = body_start;
        self.ws()?;
        let v = self.value(0)?;
        debug_assert!(self.i <= body_end);
        self.i = end;
        Ok(v)
    }

    /// `name.key=VALUE;` или `name["key"]=VALUE;` перед `return`. При `apply` значение записывается в аргумент `name`.
    fn assignment(&mut self, apply: bool) -> Result<(), String> {
        let at = self.i;
        let bad = || format!("unexpected statement at byte {at}");
        let name = self.ident().ok_or_else(bad)?;
        let key = if self.eat(b'.') {
            self.ident().ok_or_else(bad)?.to_string()
        } else if self.eat(b'[') {
            let k = match self.peek() {
                Some(q @ (b'"' | b'\'')) => self.string(q)?,
                _ => self.number()?.to_string(),
            };
            self.expect(b']')?;
            k
        } else {
            return Err("missing return".into());
        };
        self.ws()?;
        self.expect(b'=')?;
        if apply {
            let v = self.value(0)?;
            let slot = *self.params.get(name).ok_or_else(|| format!("unbound identifier '{name}'"))?;
            match self.args.get_mut(slot) {
                Some(Value::Object(o)) => {
                    o.insert(key, v);
                }
                Some(Value::Array(a)) => {
                    let i: usize = key.parse().map_err(|_| bad())?;
                    if i > 100_000 {
                        return Err(bad());
                    }
                    if a.len() <= i {
                        a.resize(i + 1, Value::Null);
                    }
                    a[i] = v;
                }
                _ => return Err(bad()),
            }
        } else {
            self.skip_value()?;
        }
        self.ws()?;
        self.expect(b';')?;
        self.ws()
    }

    /// Пропустить значение: синтаксис проверяется, имена не подставляются.
    fn skip_value(&mut self) -> Result<(), String> {
        self.skipping = true;
        let r = self.value(0).map(|_| ());
        self.skipping = false;
        r
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth >= MAX_DEPTH {
            return Err("nesting too deep".into());
        }
        self.ws()?;
        let c = self.peek().ok_or_else(|| "unexpected end of input".to_string())?;
        match c {
            b'{' => self.object(depth),
            b'[' => self.array(depth),
            b'"' | b'\'' => self.string(c).map(Value::String),
            b'-' | b'+' | b'0'..=b'9' | b'.' => self.number(),
            b'!' => {
                self.i += 1;
                self.ws()?;
                match self.peek() {
                    Some(b'0') => {
                        self.i += 1;
                        Ok(Value::Bool(true))
                    }
                    Some(b'1') => {
                        self.i += 1;
                        Ok(Value::Bool(false))
                    }
                    _ => Err(format!("unexpected character at byte {}", self.i)),
                }
            }
            _ => {
                let at = self.i;
                let id = self.ident().ok_or_else(|| format!("unexpected character at byte {at}"))?;
                match id {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    "null" | "undefined" => Ok(Value::Null),
                    // `new Set([...])` сериализуется в JSON как `{}`
                    "new" => {
                        self.ws()?;
                        let name = self.ident().ok_or_else(|| format!("unexpected character at byte {}", self.i))?;
                        if name != "Set" && name != "Map" {
                            return Err(format!("unsupported constructor '{name}'"));
                        }
                        self.ws()?;
                        self.expect(b'(')?;
                        self.ws()?;
                        if !self.eat(b')') {
                            self.value(depth + 1)?;
                            self.ws()?;
                            self.expect(b')')?;
                        }
                        Ok(Value::Object(Map::new()))
                    }
                    "void" => {
                        self.value(depth + 1)?;
                        Ok(Value::Null)
                    }
                    other => match self.params.get(other) {
                        Some(&k) => Ok(self.args.get(k).cloned().unwrap_or(Value::Null)),
                        None if self.skipping => Ok(Value::Null),
                        None => Err(format!("unbound identifier '{other}'")),
                    },
                }
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, String> {
        self.i += 1;
        let mut out = Vec::new();
        loop {
            self.ws()?;
            match self.peek() {
                None => return Err("unterminated array".into()),
                Some(b']') => {
                    self.i += 1;
                    return Ok(Value::Array(out));
                }
                _ => {}
            }
            out.push(self.value(depth + 1)?);
            self.ws()?;
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {}
                None => return Err("unterminated array".into()),
                _ => return Err(format!("unexpected character at byte {}", self.i)),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, String> {
        self.i += 1;
        let mut out = Map::new();
        loop {
            self.ws()?;
            let key = match self.peek() {
                None => return Err("unterminated object".into()),
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Value::Object(out));
                }
                Some(q @ (b'"' | b'\'')) => self.string(q)?,
                Some(b'0'..=b'9' | b'-' | b'.') => match self.number()? {
                    Value::Number(n) => n.to_string(),
                    _ => unreachable!(),
                },
                _ => {
                    let at = self.i;
                    self.ident().ok_or_else(|| format!("unexpected character at byte {at}"))?.to_string()
                }
            };
            self.ws()?;
            if self.peek().is_none() {
                return Err("unterminated object".into());
            }
            self.expect(b':')?;
            let v = self.value(depth + 1)?;
            out.insert(key, v);
            self.ws()?;
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {}
                None => return Err("unterminated object".into()),
                _ => return Err(format!("unexpected character at byte {}", self.i)),
            }
        }
    }

    fn number(&mut self) -> Result<Value, String> {
        let at = self.i;
        let mut neg = false;
        if let Some(c @ (b'-' | b'+')) = self.peek() {
            neg = c == b'-';
            self.i += 1;
        }
        let st = self.i;
        if self.starts_with(b"0x") || self.starts_with(b"0X") {
            self.i += 2;
            let h = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                self.i += 1;
            }
            if h == self.i {
                return Err(format!("unexpected character at byte {}", self.i));
            }
            let t = std::str::from_utf8(&self.s[h..self.i]).unwrap_or("0");
            return Ok(match i64::from_str_radix(t, 16) {
                Ok(n) => Value::Number(Number::from(if neg { -n } else { n })),
                Err(_) => float(u128::from_str_radix(t, 16).map(|n| n as f64).unwrap_or(f64::INFINITY), neg, at)?,
            });
        }
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.i += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            let e = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
            if e == self.i {
                return Err(format!("unexpected character at byte {}", self.i));
            }
        }
        if st == self.i || (self.i == st + 1 && self.s[st] == b'.') {
            return Err(format!("unexpected character at byte {at}"));
        }
        let t = std::str::from_utf8(&self.s[st..self.i]).map_err(|e| e.to_string())?;
        if !is_float && let Ok(n) = t.parse::<i64>() {
            return Ok(Value::Number(Number::from(if neg { -n } else { n })));
        }
        let f: f64 = t.parse().map_err(|_| format!("bad number at byte {at}"))?;
        // 1e3 в JS — целое число
        if is_float && f.fract() == 0.0 && f.abs() < 9.0e15 {
            let n = f as i64;
            return Ok(Value::Number(Number::from(if neg { -n } else { n })));
        }
        float(f, neg, at)
    }

    fn string(&mut self, q: u8) -> Result<String, String> {
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = match self.peek() {
                None => return Err("unterminated string".into()),
                Some(c) => c,
            };
            self.i += 1;
            if c == q {
                return String::from_utf8(out).map_err(|_| "invalid utf-8 in string".to_string());
            }
            if c != b'\\' {
                out.push(c);
                continue;
            }
            let e = self.peek().ok_or_else(|| "unterminated string".to_string())?;
            self.i += 1;
            let push = |ch: char, out: &mut Vec<u8>| {
                let mut b = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
            };
            match e {
                b'n' => out.push(b'\n'),
                b't' => out.push(b'\t'),
                b'r' => out.push(b'\r'),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'v' => out.push(11),
                b'0' => out.push(0),
                b'\r' => {
                    self.eat(b'\n');
                }
                b'\n' => {}
                b'x' => {
                    let n = self.hex(2)?;
                    push(char::from_u32(n).unwrap_or('\u{FFFD}'), &mut out);
                }
                b'u' => {
                    let n = if self.eat(b'{') {
                        let st = self.i;
                        while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                            self.i += 1;
                        }
                        let t = std::str::from_utf8(&self.s[st..self.i]).unwrap_or("");
                        let n = u32::from_str_radix(t, 16).map_err(|_| format!("bad escape at byte {st}"))?;
                        self.expect(b'}')?;
                        n
                    } else {
                        self.hex(4)?
                    };
                    let ch = if (0xD800..0xDC00).contains(&n) {
                        // старший суррогат: ждём младший
                        if self.starts_with(b"\\u") {
                            let save = self.i;
                            self.i += 2;
                            match self.hex(4) {
                                Ok(lo) if (0xDC00..0xE000).contains(&lo) => {
                                    char::from_u32(0x10000 + ((n - 0xD800) << 10) + (lo - 0xDC00)).unwrap_or('\u{FFFD}')
                                }
                                _ => {
                                    self.i = save;
                                    '\u{FFFD}'
                                }
                            }
                        } else {
                            '\u{FFFD}'
                        }
                    } else {
                        char::from_u32(n).unwrap_or('\u{FFFD}')
                    };
                    push(ch, &mut out);
                }
                // любой другой символ — он сам; многобайтовые копируются побайтно
                other => out.push(other),
            }
        }
    }

    fn hex(&mut self, n: usize) -> Result<u32, String> {
        let end = self.i + n;
        let t = self
            .s
            .get(self.i..end)
            .and_then(|b| std::str::from_utf8(b).ok())
            .ok_or_else(|| format!("bad escape at byte {}", self.i))?;
        let v = u32::from_str_radix(t, 16).map_err(|_| format!("bad escape at byte {}", self.i))?;
        self.i = end;
        Ok(v)
    }
}

fn float(f: f64, neg: bool, at: usize) -> Result<Value, String> {
    let f = if neg { -f } else { f };
    Number::from_f64(f).map(Value::Number).ok_or_else(|| format!("non-finite number at byte {at}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn example_from_nuxt() {
        let v = parse_nuxt(r#"window.__NUXT__=(function(a,b,c){return {layout:"default",data:[{}],n:a,items:[b,c]}}(1,"x",void 0));"#).unwrap();
        assert_eq!(v, json!({"layout":"default","data":[{}],"n":1,"items":["x",null]}));
    }

    #[test]
    fn plain_literal() {
        assert_eq!(parse_nuxt(" {a:1,'b':[true,null,],\"c\":-2.5,} ").unwrap(), json!({"a":1,"b":[true,null],"c":-2.5}));
    }

    #[test]
    fn prefix_and_semicolon() {
        assert_eq!(parse_nuxt("window.__NUXT__ = {a:1};").unwrap(), json!({"a":1}));
    }

    #[test]
    fn call_outside_parentheses() {
        assert_eq!(parse_nuxt("(function(a){return {x:a}})(5)").unwrap(), json!({"x":5}));
        assert_eq!(parse_nuxt("function(a){return [a]}(5)").unwrap(), json!([5]));
    }

    #[test]
    fn special_parameter_names() {
        let v = parse_nuxt("(function(a$,_,$,do0,a_){return [a$,_,$,do0,a_]}(1,2,3,4,5))").unwrap();
        assert_eq!(v, json!([1, 2, 3, 4, 5]));
    }

    #[test]
    fn escapes_and_text() {
        let v = parse_nuxt(r#"["kz\u002Fuko","Шымкент",'it\'s',"\ud83d\ude00","\x41\n\u{1F600}","a\
b","\ud800x"]"#).unwrap();
        assert_eq!(v, json!(["kz/uko", "Шымкент", "it's", "😀", "A\n😀", "ab", "\u{FFFD}x"]));
    }

    #[test]
    fn numbers_and_keywords() {
        let v = parse_nuxt("[!0,!1,void 0,-5,+2,1e3,0x1f,.5,9223372036854775808,undefined]").unwrap();
        assert_eq!(v, json!([true, false, null, -5, 2, 1000, 31, 0.5, 9223372036854775808.0, null]));
    }

    #[test]
    fn substitution_clones_arrays() {
        let v = parse_nuxt("(function(a){return {x:a,y:a}}([1,[2]]))").unwrap();
        assert_eq!(v, json!({"x":[1,[2]],"y":[1,[2]]}));
    }

    #[test]
    fn missing_arguments_are_null() {
        assert_eq!(parse_nuxt("(function(a,b){return [a,b]}(1))").unwrap(), json!([1, null]));
    }

    #[test]
    fn new_set_serialises_like_json_stringify() {
        assert_eq!(parse_nuxt("{a:new Set([1,2]),b:new Set([])}").unwrap(), json!({"a":{},"b":{}}));
        assert!(parse_nuxt("[new Date(1)]").unwrap_err().contains("Date"));
    }

    #[test]
    fn comments_are_ignored() {
        assert_eq!(parse_nuxt("/* x */ [1, // y\n 2]").unwrap(), json!([1, 2]));
    }

    #[test]
    fn shared_objects_filled_before_return() {
        let v = parse_nuxt(r#"window.__NUXT__=(function(a,b,c){b.in=c;c.key="used";c["data"]={x:a};c.n=[1];return {opt:[c],one:b,z:a}}(5,{},{}));"#).unwrap();
        assert_eq!(v, serde_json::json!({"opt": [{"key": "used", "data": {"x": 5}, "n": [1]}], "one": {"in": {"key": "used", "data": {"x": 5}, "n": [1]}}, "z": 5}));
        assert_eq!(parse_nuxt(r#"(function(a){a[0]=1;a[2]=3;return a}([]))"#).unwrap(), serde_json::json!([1, null, 3]));
        for bad in ["(function(a){a.x=1;}({}))", "(function(a){b.x=1;return a}({}))", "(function(a){a.x=1;return a}(5))", "(function(a){alert(1);return a}({}))", "(function(a){a[999999999]=1;return a}([]))"] {
            assert!(parse_nuxt(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn errors() {
        assert!(parse_nuxt("(function(a){return b}(1))").unwrap_err().contains('b'));
        assert!(parse_nuxt("[\"abc").unwrap_err().contains("unterminated"));
        assert!(parse_nuxt("[1,2").unwrap_err().contains("unterminated"));
        assert!(parse_nuxt("{a:1").unwrap_err().contains("unterminated"));
        assert!(parse_nuxt("[1] x").unwrap_err().contains("trailing"));
        assert!(parse_nuxt("(function(a){a}(1))").unwrap_err().contains("return"));
        assert!(parse_nuxt("[NaN]").is_err());
        assert!(parse_nuxt("[1,@]").unwrap_err().contains("byte"));
    }

    #[test]
    fn depth_limit() {
        let ok = format!("{}{}", "[".repeat(64), "]".repeat(64));
        assert!(parse_nuxt(&ok).is_ok());
        let deep = format!("{}{}", "[".repeat(65), "]".repeat(65));
        assert!(parse_nuxt(&deep).unwrap_err().contains("deep"));
    }

    #[test]
    fn oversize_input_rejected() {
        let big = " ".repeat(MAX_INPUT + 1);
        assert!(parse_nuxt(&big).unwrap_err().contains("large"));
    }

    #[test]
    fn many_parameters_are_fast() {
        let names: Vec<String> = (0..3000).map(|i| format!("p{i}")).collect();
        let args: Vec<String> = (0..3000).map(|i| format!("\"значение {i}\"")).collect();
        let body: Vec<String> = (0..3000).map(|i| format!("p{i}")).collect();
        let s = format!("(function({}){{return [{}]}}({}))", names.join(","), body.join(","), args.join(","));
        let t = std::time::Instant::now();
        let v = parse_nuxt(&s).unwrap();
        assert_eq!(v[2999], json!("значение 2999"));
        assert!(t.elapsed().as_millis() < 2000);
    }

    /// Реальная страница (если файл-образец есть локально): результат совпадает с вычислением в Node.
    #[test]
    #[ignore = "нужны образцы /tmp/kaspi/nx_c268.*"]
    fn matches_node_oracle() {
        let js = std::fs::read_to_string("/tmp/kaspi/nx_c268.js").unwrap();
        let st = js.find("window.__NUXT__=").unwrap();
        let en = js.find("\nrequire(").unwrap();
        let got = parse_nuxt(&js[st..en]).unwrap();
        let want: Value = serde_json::from_str(&std::fs::read_to_string("/tmp/kaspi/nx_c268.json").unwrap()).unwrap();
        // JSON.stringify опускает undefined в объектах, мы отдаём null: для потребителей это одно и то же
        fn strip(v: Value) -> Value {
            match v {
                Value::Object(m) => Value::Object(m.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k, strip(v))).collect()),
                Value::Array(a) => Value::Array(a.into_iter().map(strip).collect()),
                o => o,
            }
        }
        assert_eq!(strip(got), strip(want));
    }
}
