//! CSV writer: UTF-8, optional BOM (Excel needs it for Cyrillic), proper quoting via the `csv` crate,
//! selectable delimiter and neutralisation of spreadsheet formulas.
use super::{header, value, Val};
use crate::listings::Row;
use anyhow::Result;

/// Cells starting with these characters are executed as formulas by Excel/LibreOffice when a CSV is
/// opened ("CSV injection"). Listing titles are written by strangers, so such text gets a leading `'`.
pub fn guard(s: &str) -> String {
    match s.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{s}"),
        _ => s.to_string(),
    }
}

pub fn num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 { format!("{n:.0}") } else { format!("{n}") }
}

fn cell(v: Val) -> String {
    match v {
        Val::Empty => String::new(),
        Val::Num(n) => num(n),
        Val::Date(d) => d.format("%Y-%m-%d %H:%M").to_string(),
        Val::Text(t) => guard(&t),
    }
}

pub fn write(rows: &[Row], cols: &[String], delimiter: char, bom: bool) -> Result<Vec<u8>> {
    let mut out: Vec<u8> = vec![];
    if bom {
        out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    let delim = if delimiter.is_ascii() { delimiter as u8 } else { b',' };
    let mut w = ::csv::WriterBuilder::new().delimiter(delim).from_writer(&mut out);
    w.write_record(cols.iter().map(|c| header(c)))?;
    for r in rows {
        w.write_record(cols.iter().map(|c| cell(value(r, c))))?;
    }
    w.flush()?;
    drop(w);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(title: &str) -> Row {
        Row { domain: "olx.pl".into(), listing_id: 1, title: title.into(), url: "https://x/1".into(), price: Some(1234.5), currency: Some("PLN".into()), city: Some("Łódź".into()), ..Default::default() }
    }
    fn cols(k: &[&str]) -> Vec<String> {
        k.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn formulas_are_neutralised_everything_else_is_untouched() {
        assert_eq!(guard("=HYPERLINK(\"http://evil\")"), "'=HYPERLINK(\"http://evil\")");
        for bad in ["+1+1", "-2+3", "@SUM(A1)", "\tcmd", "\rcmd"] {
            assert!(guard(bad).starts_with('\''), "{bad:?}");
        }
        assert_eq!(guard("Rower 26\""), "Rower 26\"");
        assert_eq!(guard(""), "");
    }

    #[test]
    fn utf8_bom_quoting_delimiter_and_numbers() {
        let rows = vec![row("Велосипед, \"горный\"\nс переносом"), row("=cmd|' /C calc'!A0")];
        let bytes = write(&rows, &cols(&["title", "price", "currency", "city"]), ';', true).unwrap();
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        let text = String::from_utf8(bytes[3..].to_vec()).unwrap();
        // read it back with the same dialect: round trip must preserve every value
        let mut rd = ::csv::ReaderBuilder::new().delimiter(b';').from_reader(text.as_bytes());
        let recs: Vec<Vec<String>> = rd.records().map(|r| r.unwrap().iter().map(String::from).collect()).collect();
        assert_eq!(rd.headers().unwrap().iter().collect::<Vec<_>>(), ["Название", "Цена", "Валюта", "Город"]);
        assert_eq!(recs[0], ["Велосипед, \"горный\"\nс переносом", "1234.5", "PLN", "Łódź"]);
        assert_eq!(recs[1][0], "'=cmd|' /C calc'!A0", "formula neutralised");
        let no_bom = write(&rows, &cols(&["title"]), ',', false).unwrap();
        assert!(String::from_utf8(no_bom).unwrap().starts_with("Название"));
        assert_eq!(num(6000.0), "6000");
    }

    #[test]
    fn only_selected_columns_in_the_given_order() {
        let bytes = write(&[row("T")], &cols(&["city", "title"]), '\t', false).unwrap();
        assert_eq!(String::from_utf8(bytes).unwrap(), "Город\tНазвание\nŁódź\tT\n");
    }
}
