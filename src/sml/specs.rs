//! Numeric product characteristics extracted from lower-cased text.
//!
//! One pass over the bytes. Digits are ASCII, so byte indices are always
//! char boundaries where they are sliced. Each parsed number allocates one
//! small String for f64 parsing; unit matching uses a fixed table.

use std::collections::HashSet;

#[derive(Clone, Copy)]
enum Kind {
    /// value * factor, reported under the unit's key
    Scale(f64),
    /// liter: only with a decimal part or value <= 10
    Liter,
    /// rooms: integer 1..=10
    Rooms,
    /// year: integer 1950..=2035
    Year,
}

#[derive(Clone, Copy)]
struct Unit {
    text: &'static str,
    key: &'static str,
    kind: Kind,
}

const fn unit(text: &'static str, key: &'static str, kind: Kind) -> Unit {
    Unit { text, key, kind }
}

/// Order does not change results: a match is accepted only if the
/// character after it is not alphanumeric.
const UNITS: &[Unit] = &[
    unit("gb", "gb", Kind::Scale(1.0)),
    unit("гб", "gb", Kind::Scale(1.0)),
    unit("gb.", "gb", Kind::Scale(1.0)),
    unit("tb", "gb", Kind::Scale(1024.0)),
    unit("тб", "gb", Kind::Scale(1024.0)),
    unit("ghz", "ghz", Kind::Scale(1.0)),
    unit("ггц", "ghz", Kind::Scale(1.0)),
    unit("\"", "inch", Kind::Scale(1.0)),
    unit("″", "inch", Kind::Scale(1.0)),
    unit("inch", "inch", Kind::Scale(1.0)),
    unit("дюймов", "inch", Kind::Scale(1.0)),
    unit("дюйма", "inch", Kind::Scale(1.0)),
    unit("дюйм", "inch", Kind::Scale(1.0)),
    unit("cali", "inch", Kind::Scale(1.0)),
    unit("м2", "m2", Kind::Scale(1.0)),
    unit("м²", "m2", Kind::Scale(1.0)),
    unit("m2", "m2", Kind::Scale(1.0)),
    unit("m²", "m2", Kind::Scale(1.0)),
    unit("кв.м", "m2", Kind::Scale(1.0)),
    unit("кв м", "m2", Kind::Scale(1.0)),
    unit("кв. м", "m2", Kind::Scale(1.0)),
    unit("тыс км", "km", Kind::Scale(1000.0)),
    unit("тыс. км", "km", Kind::Scale(1000.0)),
    unit("тыс.км", "km", Kind::Scale(1000.0)),
    unit("км", "km", Kind::Scale(1.0)),
    unit("km", "km", Kind::Scale(1.0)),
    unit("л", "liter", Kind::Liter),
    unit("l", "liter", Kind::Liter),
    unit("mah", "mah", Kind::Scale(1.0)),
    unit("мач", "mah", Kind::Scale(1.0)),
    unit("ма*ч", "mah", Kind::Scale(1.0)),
    unit("kw", "watt", Kind::Scale(1000.0)),
    unit("квт", "watt", Kind::Scale(1000.0)),
    unit("вт", "watt", Kind::Scale(1.0)),
    unit("w", "watt", Kind::Scale(1.0)),
    unit("-комнатная", "rooms", Kind::Rooms),
    unit("-комн.", "rooms", Kind::Rooms),
    unit("-комн", "rooms", Kind::Rooms),
    unit("комн", "rooms", Kind::Rooms),
    unit("-к", "rooms", Kind::Rooms),
    unit("к.кв", "rooms", Kind::Rooms),
    unit("года", "year", Kind::Year),
    unit("год", "year", Kind::Year),
    unit("г.", "year", Kind::Year),
    unit("г", "year", Kind::Year),
    unit("rok", "year", Kind::Year),
    unit("r.", "year", Kind::Year),
];

/// Returns (key, value) pairs in order of appearance, exact duplicates removed.
pub fn extract_specs(text: &str) -> Vec<(&'static str, f64)> {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut out: Vec<(&'static str, f64)> = Vec::new();

    let mut i = 0;
    while i < n {
        if !bytes[i].is_ascii_digit() || !starts_number(text, i) {
            i += 1;
            continue;
        }
        let (end, value, decimal) = scan_number(text, i);

        // "8/256gb": two numbers joined by '/' before a plain gb unit.
        if end + 1 < n && bytes[end] == b'/' && bytes[end + 1].is_ascii_digit() {
            let (end2, value2, _) = scan_number(text, end + 1);
            if let Some((u, after)) = match_unit(text, end2) {
                if u.key == "gb" && matches!(u.kind, Kind::Scale(f) if f == 1.0) {
                    out.push(("gb", value));
                    out.push(("gb", value2));
                    i = after;
                    continue;
                }
            }
        }

        match match_unit(text, end) {
            Some((u, after)) => {
                if let Some(v) = apply(u, value, decimal, &text[after..]) {
                    out.push((u.key, v));
                }
            }
            None => {
                // A bare 4-digit year must be a whole token.
                if !decimal
                    && (1990.0..=2035.0).contains(&value)
                    && whole_token(text, i, end)
                {
                    out.push(("year", value));
                }
            }
        }
        i = end;
    }

    let mut seen: HashSet<(&'static str, u64)> = HashSet::with_capacity(out.len());
    out.retain(|&(key, value)| seen.insert((key, value.to_bits())));
    out
}

/// A number may start here: the previous char is not alphanumeric, '.' or ','.
fn starts_number(text: &str, i: usize) -> bool {
    match text[..i].chars().next_back() {
        None => true,
        Some(c) => !(c.is_alphanumeric() || c == '.' || c == ','),
    }
}

/// Scans digits with an optional single '.' or ',' decimal part.
/// Returns (end index, value, has_decimal_part).
fn scan_number(text: &str, start: usize) -> (usize, f64, bool) {
    let b = text.as_bytes();
    let mut j = start;
    while j < b.len() && b[j].is_ascii_digit() {
        j += 1;
    }
    let mut decimal = false;
    if j + 1 < b.len() && (b[j] == b'.' || b[j] == b',') && b[j + 1].is_ascii_digit() {
        decimal = true;
        j += 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
    }
    let raw = text[start..j].replace(',', ".");
    let value = raw.parse::<f64>().unwrap_or(0.0);
    (j, value, decimal)
}

/// Matches a unit after zero or one space. Returns the unit and the index after it.
fn match_unit(text: &str, end: usize) -> Option<(Unit, usize)> {
    let (pos, rest) = match text[end..].strip_prefix(' ') {
        Some(r) => (end + 1, r),
        None => (end, &text[end..]),
    };
    for &u in UNITS {
        if rest.starts_with(u.text) {
            let after = pos + u.text.len();
            if is_boundary(text, after) {
                return Some((u, after));
            }
        }
    }
    None
}

/// True when the char at `at` is missing or not alphanumeric.
fn is_boundary(text: &str, at: usize) -> bool {
    text[at..].chars().next().map_or(true, |c| !c.is_alphanumeric())
}

/// True when neither neighbour of [start, end) is alphanumeric or one of '.', ',', '-', '/'.
fn whole_token(text: &str, start: usize, end: usize) -> bool {
    let ok = |c: char| !(c.is_alphanumeric() || matches!(c, '.' | ',' | '-' | '/'));
    text[..start].chars().next_back().map_or(true, ok)
        && text[end..].chars().next().map_or(true, ok)
}

/// Applies the unit's conversion and validity rule. `rest` is the text after the unit.
fn apply(u: Unit, value: f64, decimal: bool, rest: &str) -> Option<f64> {
    match u.kind {
        Kind::Scale(f) => {
            if u.key == "km" && (rest.starts_with("/ч") || rest.starts_with("/h")) {
                None
            } else {
                Some(value * f)
            }
        }
        Kind::Liter => (decimal || value <= 10.0).then_some(value),
        Kind::Rooms => (!decimal && (1.0..=10.0).contains(&value)).then_some(value),
        Kind::Year => (!decimal && (1950.0..=2035.0).contains(&value)).then_some(value),
    }
}

#[cfg(test)]
mod tests {
    use super::extract_specs;

    fn ex(s: &str) -> Vec<(&'static str, f64)> {
        extract_specs(s)
    }

    #[test]
    fn gb_units() {
        assert_eq!(ex("8/256gb"), vec![("gb", 8.0), ("gb", 256.0)]);
        assert_eq!(ex("8/256 гб"), vec![("gb", 8.0), ("gb", 256.0)]);
        assert_eq!(ex("128gb 8gb"), vec![("gb", 128.0), ("gb", 8.0)]);
        assert_eq!(ex("16 gb 16gb"), vec![("gb", 16.0)]);
        assert_eq!(ex("1 tb"), vec![("gb", 1024.0)]);
        assert_eq!(ex("2 тб"), vec![("gb", 2048.0)]);
        assert_eq!(ex("8 gb."), vec![("gb", 8.0)]);
        assert_eq!(ex("8 g"), vec![]);
        assert_eq!(ex("8 г"), vec![]);
        assert_eq!(ex("5g"), vec![]);
        assert_eq!(ex("3/9 этаж"), vec![]);
        assert_eq!(ex("iphone 13 128gb"), vec![("gb", 128.0)]);
    }

    #[test]
    fn ghz_inch_watt_mah() {
        assert_eq!(ex("2.4 ghz"), vec![("ghz", 2.4)]);
        assert_eq!(ex("3,5 ггц"), vec![("ghz", 3.5)]);
        assert_eq!(ex("13.3\""), vec![("inch", 13.3)]);
        assert_eq!(ex("15.6 дюйма"), vec![("inch", 15.6)]);
        assert_eq!(ex("14 inch"), vec![("inch", 14.0)]);
        assert_eq!(ex("27 cali"), vec![("inch", 27.0)]);
        assert_eq!(ex("6.1″"), vec![("inch", 6.1)]);
        assert_eq!(ex("65 вт"), vec![("watt", 65.0)]);
        assert_eq!(ex("60w"), vec![("watt", 60.0)]);
        assert_eq!(ex("1.2 kw"), vec![("watt", 1200.0)]);
        assert_eq!(ex("2 квт"), vec![("watt", 2000.0)]);
        assert_eq!(ex("5000 mah"), vec![("mah", 5000.0)]);
        assert_eq!(ex("4000 мач"), vec![("mah", 4000.0)]);
        assert_eq!(ex("3000 ма*ч"), vec![("mah", 3000.0)]);
    }

    #[test]
    fn m2_units() {
        for s in ["45 м2", "45 м²", "45 m2", "45 m²", "45 кв.м", "45 кв м", "45 кв. м"] {
            assert_eq!(ex(s), vec![("m2", 45.0)], "input: {s}");
        }
    }

    #[test]
    fn km_units() {
        assert_eq!(ex("пробег 120 тыс. км"), vec![("km", 120000.0)]);
        assert_eq!(ex("120 тыс км"), vec![("km", 120000.0)]);
        assert_eq!(ex("120 тыс.км"), vec![("km", 120000.0)]);
        assert_eq!(ex("120 км"), vec![("km", 120.0)]);
        assert_eq!(ex("50 km"), vec![("km", 50.0)]);
        assert_eq!(ex("120 км/ч"), vec![]);
        assert_eq!(ex("120 km/h"), vec![]);
    }

    #[test]
    fn liter_units() {
        assert_eq!(ex("1.5 л"), vec![("liter", 1.5)]);
        assert_eq!(ex("5 l"), vec![("liter", 5.0)]);
        assert_eq!(ex("12,5 l"), vec![("liter", 12.5)]);
        assert_eq!(ex("12 л"), vec![]);
    }

    #[test]
    fn rooms_units() {
        assert_eq!(ex("3-комнатная"), vec![("rooms", 3.0)]);
        assert_eq!(ex("2 комн"), vec![("rooms", 2.0)]);
        assert_eq!(ex("2-комн."), vec![("rooms", 2.0)]);
        assert_eq!(ex("2-к"), vec![("rooms", 2.0)]);
        assert_eq!(ex("2 к.кв"), vec![("rooms", 2.0)]);
        assert_eq!(ex("11-комн"), vec![]);
        assert_eq!(ex("2.5 комн"), vec![]);
    }

    #[test]
    fn year_rules() {
        assert_eq!(ex("2015 г"), vec![("year", 2015.0)]);
        assert_eq!(ex("2015 г."), vec![("year", 2015.0)]);
        assert_eq!(ex("1995 года"), vec![("year", 1995.0)]);
        assert_eq!(ex("2000 rok"), vec![("year", 2000.0)]);
        assert_eq!(ex("2001 r."), vec![("year", 2001.0)]);
        assert_eq!(ex("1949 г."), vec![]);
        assert_eq!(ex("2036 год"), vec![]);
        assert_eq!(ex("в 2015 году"), vec![("year", 2015.0)]);
        assert_eq!(ex("2015.5"), vec![]);
        assert_eq!(ex("1/2015"), vec![]);
        assert_eq!(ex("2015-2016"), vec![]);
        assert_eq!(ex("v2015"), vec![]);
        assert_eq!(ex("1989"), vec![]);
    }

    #[test]
    fn mixed_examples() {
        assert_eq!(
            ex("квартира 54,5 м², 2-комн, 3/9 этаж"),
            vec![("m2", 54.5), ("rooms", 2.0)]
        );
        assert_eq!(
            ex("ноутбук 8/256 гб 13.3\" 2020 г."),
            vec![("gb", 8.0), ("gb", 256.0), ("inch", 13.3), ("year", 2020.0)]
        );
        assert_eq!(ex("пробег 120 тыс. км"), vec![("km", 120000.0)]);
        assert_eq!(ex("120 км/ч"), vec![]);
        assert_eq!(ex("iphone 13 128gb"), vec![("gb", 128.0)]);
        assert_eq!(ex("5g"), vec![]);
        assert_eq!(ex("4k"), vec![]);
    }

    #[test]
    fn edge_inputs_do_not_panic() {
        assert_eq!(ex(""), vec![]);
        assert_eq!(ex("%"), vec![]);
        assert_eq!(ex("гб"), vec![]);
        assert_eq!(ex("8/"), vec![]);
        assert_eq!(ex("²²²"), vec![]);
        let big = ex("12345678901234567890 гб");
        assert_eq!(big.len(), 1);
        assert_eq!(big[0].0, "gb");
        assert!(big[0].1 > 1.0e19);
    }
}
