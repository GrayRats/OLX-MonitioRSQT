//! Export of the listings workspace to CSV and XLSX.
//! Everything coming from OLX is untrusted text: CSV cells are neutralised against spreadsheet
//! formula injection and XLSX cells are always written as plain strings (never as formulas).
pub mod csv;
pub mod xlsx;

use crate::listings::{self, ListingFilter, Row};
use crate::store::Store;
use crate::verdict::{cost_level_label, Verdict};
use anyhow::{bail, Result};
use chrono::{DateTime, FixedOffset};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Xlsx,
    Csv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    All,
    Filtered,
    Selected,
    Rated,
    WithAi,
    WithoutAi,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    pub format: Format,
    pub mode: Mode,
    /// Column keys in output order (see [`COLUMNS`]).
    pub columns: Vec<String>,
    #[serde(default = "default_delim")]
    pub delimiter: String,
    #[serde(default = "yes")]
    pub bom: bool,
    /// `domain:id` keys for [`Mode::Selected`].
    #[serde(default)]
    pub selected: Vec<String>,
}
fn default_delim() -> String {
    ",".into()
}
fn yes() -> bool {
    true
}

/// Export columns: the table columns plus a few that only make sense in a file.
pub const EXTRA_COLUMNS: &[(&str, &str)] = &[("seller", "Продавец"), ("url", "Ссылка")];

pub fn all_columns() -> Vec<(&'static str, String)> {
    listings::COLUMNS.iter().chain(EXTRA_COLUMNS.iter()).map(|c| (c.0, crate::i18n::tr(c.1))).collect()
}
pub fn label(key: &str) -> String {
    all_columns().into_iter().find(|c| c.0 == key).map(|c| c.1).unwrap_or_default()
}

/// A typed cell value (numbers and dates stay numbers and dates, so Excel can sort and filter them).
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Empty,
    Text(String),
    Num(f64),
    Date(DateTime<FixedOffset>),
}

fn text_or_empty(s: String) -> Val {
    if s.is_empty() || s == "—" { Val::Empty } else { Val::Text(s) }
}

pub fn value(r: &Row, key: &str) -> Val {
    match key {
        "title" => Val::Text(r.title.clone()),
        "price" => r.price.map_or(Val::Empty, Val::Num),
        "currency" => r.currency.clone().map_or(Val::Empty, Val::Text),
        "state" => text_or_empty(listings::state_label(r.state.as_deref())),
        "exchange" => Val::Text(crate::i18n::tr(match r.exchange {
            Some(true) => "Да",
            Some(false) => "Нет",
            None => "Неизвестно",
        })),
        "ai" => r.ai.as_ref().map_or(Val::Empty, |a| Val::Num(a.score as f64)),
        "verdict" => r.ai.as_ref().map_or(Val::Empty, |a| Val::Text(Verdict::from_score(a.score).label())),
        "description" => text_or_empty(listings::strip_html(&r.description)),
        "risks" => r.ai.as_ref().map_or(Val::Empty, |a| text_or_empty(a.risks.join("; "))),
        "hidden_costs" => r.ai.as_ref().map_or(Val::Empty, |a| {
            let mut s = cost_level_label(&a.cost_level).to_string();
            if !a.hidden_costs.is_empty() {
                s += &format!(": {}", a.hidden_costs.join("; "));
            }
            Val::Text(s)
        }),
        "city" => r.city.clone().map_or(Val::Empty, Val::Text),
        "date" => r
            .created
            .as_deref()
            .or(Some(r.first_seen.as_str()))
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map_or(Val::Empty, Val::Date),
        "price_history" => text_or_empty(listings::cell(r, "price_history").display),
        "source" => Val::Text(r.domain.clone()),
        "price_m2" => r.price_per_m2().map_or(Val::Empty, Val::Num),
        "vs_median" => match r.realty.as_ref().and_then(|x| x.assessment.as_ref()) {
            Some(Ok(a)) => Val::Num(a.deviation_pct),
            _ => Val::Empty,
        },
        "rooms" => r.realty.as_ref().and_then(|x| x.rooms).map_or(Val::Empty, |n| Val::Num(f64::from(n))),
        "area" => r.realty.as_ref().and_then(|x| x.area_m2).map_or(Val::Empty, Val::Num),
        "floor" => r.realty.as_ref().and_then(|x| x.floor).map_or(Val::Empty, |n| Val::Num(f64::from(n))),
        "views" => r.views.map_or(Val::Empty, |n| Val::Num(n as f64)),
        "seller" => r.seller.clone().map_or(Val::Empty, Val::Text),
        "url" => Val::Text(r.url.clone()),
        _ => Val::Empty,
    }
}

/// Requested columns, validated; a numeric price column is followed by its currency.
pub fn resolve_columns(keys: &[String]) -> Result<Vec<String>> {
    let known = all_columns();
    let mut out: Vec<String> = vec![];
    for k in keys {
        if k != "currency" && !known.iter().any(|c| c.0 == k) {
            bail!("{}", crate::i18n::trf("неизвестный столбец «{0}»", &[k]));
        }
        if !out.contains(k) {
            out.push(k.clone());
            if k == "price" && !keys.iter().any(|x| x == "currency") {
                out.push("currency".into());
            }
        }
    }
    if out.is_empty() {
        bail!("{}", crate::i18n::tr("не выбрано ни одного столбца"));
    }
    Ok(out)
}
pub fn header(key: &str) -> String {
    if key == "currency" { crate::i18n::tr("Валюта") } else { label(key) }
}

/// Rows for a request. `current` is the filter the table currently shows (used by [`Mode::Filtered`]);
/// `scope` limits every mode to these searches (empty = everything; a Telegram chat only gets its own).
pub fn select(store: &Store, req: &Request, current: &ListingFilter, scope: &[i64]) -> Result<Vec<Row>> {
    let mut f = match req.mode {
        Mode::Filtered => current.clone(),
        _ => ListingFilter { sort: current.sort.clone(), desc: current.desc, ..Default::default() },
    };
    if !scope.is_empty() {
        f.search_ids = scope.to_vec();
        f.search_id = None;
    }
    match req.mode {
        Mode::Rated => f.only_rated = true,
        Mode::WithAi => f.only_analyzed = true,
        Mode::WithoutAi => f.without_ai = true,
        _ => {}
    }
    let mut rows = store.query_listings_all(&f)?;
    if req.mode == Mode::Selected {
        let wanted: std::collections::HashSet<&str> = req.selected.iter().map(String::as_str).collect();
        rows.retain(|r| wanted.contains(r.key().as_str()));
    }
    Ok(rows)
}

/// Build the file in memory (also used to send exports through Telegram).
pub fn render(store: &Store, req: &Request, rows: &[Row]) -> Result<Vec<u8>> {
    let cols = resolve_columns(&req.columns)?;
    match req.format {
        Format::Csv => csv::write(rows, &cols, req.delimiter.chars().next().unwrap_or(','), req.bom),
        Format::Xlsx => xlsx::write(store, rows, &cols, req.mode),
    }
}

/// Select, render and save. Returns the number of exported listings.
pub fn export_to_file(store: &Store, req: &Request, current: &ListingFilter, scope: &[i64], path: &std::path::Path) -> Result<usize> {
    let rows = select(store, req, current, scope)?;
    let bytes = render(store, req, &rows)?;
    std::fs::write(path, bytes).map_err(|e| anyhow::anyhow!("{}", crate::i18n::trf("не удалось записать файл: {0}", &[&e])))?;
    Ok(rows.len())
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Search;
    use calamine::{open_workbook_from_rs, Data, Reader, Xlsx};
    use std::io::Cursor;

    /// 4 listings over 2 marketplaces; 3 analysed; one has a price history and a hostile title.
    fn fixture() -> Store {
        let st = Store::memory().unwrap();
        for d in ["olx.pl", "olx.kz"] {
            st.add_search(&Search { name: d.into(), domain: d.into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        }
        let c = st.c();
        let ins = |sid: i64, id: i64, title: &str, price: f64, cur: &str, created: &str| {
            c.execute(
                "INSERT INTO listings(search_id,listing_id,title,url,price,currency,price_local,city,created,first_seen,notified,domain,state,description)
                 VALUES(?1,?2,?3,'https://www.olx.pl/d/'||?2,?4,?5,?4,'Краков',?6,?6,1,(SELECT domain FROM searches WHERE id=?1),'used','<b>Opis</b><br>tekst')",
                rusqlite::params![sid, id, title, price, cur, created],
            )
            .unwrap();
        };
        ins(1, 1, "Rower górski", 500.0, "PLN", "2026-12-01T10:30:00+01:00");
        ins(1, 2, "=HYPERLINK(\"http://evil\",\"x\")", 900.5, "PLN", "2026-12-03T10:00:00+01:00");
        ins(1, 3, "Rower dziecięcy", 150.0, "PLN", "2026-12-02T10:00:00+01:00");
        ins(2, 9, "Велосипед", 40000.0, "KZT", "2026-12-04T10:00:00+05:00");
        for (d, id, score, cost) in [("olx.pl", 1, 92, "low"), ("olx.pl", 2, 55, "high"), ("olx.kz", 9, 81, "medium")] {
            c.execute(
                "INSERT INTO ai_analysis(domain,listing_id,score,verdict,summary,pros,risks,hidden_costs,cost_level,confidence,analyzed_at,model)
                 VALUES(?1,?2,?3,'x','Кратко','[\"Цена\"]','[\"Нет гарантии\"]','[\"Доставка\"]',?4,0.8,'2026-12-05T00:00:00Z','m')",
                rusqlite::params![d, id, score, cost],
            )
            .unwrap();
        }
        c.execute("INSERT INTO price_history VALUES(1,1,600.0,'2026-12-01T10:30:00+01:00')", []).unwrap();
        c.execute("INSERT INTO price_history VALUES(1,1,500.0,'2026-12-02T10:30:00+01:00')", []).unwrap();
        drop(c);
        st
    }

    fn req(format: Format, mode: Mode, cols: &[&str]) -> Request {
        Request { format, mode, columns: cols.iter().map(|s| s.to_string()).collect(), delimiter: ",".into(), bom: true, selected: vec![] }
    }
    fn sheet_rows(bytes: &[u8], name: &str) -> Vec<Vec<Data>> {
        let mut wb: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes.to_vec())).unwrap();
        wb.worksheet_range(name).unwrap().rows().map(|r| r.to_vec()).collect()
    }

    #[test]
    fn modes_select_the_right_rows() {
        let st = fixture();
        let cur = ListingFilter { min_price: Some(400.0), ..Default::default() };
        let n = |mode, selected: Vec<String>| {
            let mut r = req(Format::Csv, mode, &["title"]);
            r.selected = selected;
            select(&st, &r, &cur, &[]).unwrap().len()
        };
        assert_eq!(n(Mode::All, vec![]), 4, "'all' ignores the table filter");
        assert_eq!(n(Mode::Filtered, vec![]), 3, "'filtered' honours it (price ≥ 400)");
        assert_eq!(n(Mode::Selected, vec!["olx.pl:1".into(), "olx.kz:9".into(), "olx.pl:404".into()]), 2);
        assert_eq!(n(Mode::Selected, vec![]), 0);
        assert_eq!(n(Mode::Rated, vec![]), 2, "AI ≥ 80");
        assert_eq!(n(Mode::WithAi, vec![]), 3);
        assert_eq!(n(Mode::WithoutAi, vec![]), 1);
    }

    #[test]
    fn xlsx_has_four_sheets_typed_cells_and_no_formulas() {
        let st = fixture();
        let r = req(Format::Xlsx, Mode::All, &["title", "price", "ai", "date", "city", "url"]);
        let rows = select(&st, &r, &ListingFilter::default(), &[]).unwrap();
        let bytes = render(&st, &r, &rows).unwrap();
        assert_eq!(&bytes[..2], b"PK", "a real zip container");
        let wb: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes.clone())).unwrap();
        assert_eq!(wb.sheet_names(), ["Объявления", "AI-анализ", "История цен", "Статистика"]);

        let main = sheet_rows(&bytes, "Объявления");
        let head: Vec<String> = main[0].iter().map(|c| c.to_string()).collect();
        assert_eq!(head, ["Название", "Цена", "Валюта", "AI", "Дата", "Город", "Ссылка"], "currency follows price");
        assert_eq!(main.len(), 5);
        let kz = main.iter().find(|r| r[0] == Data::String("Велосипед".into())).unwrap();
        assert_eq!(kz[1], Data::Float(40000.0), "price is a number");
        assert_eq!(kz[2].to_string(), "KZT");
        assert_eq!(kz[3], Data::Float(81.0), "AI score is a number");
        assert!(matches!(kz[4], Data::DateTime(_)), "date is a real Excel date, got {:?}", kz[4]);
        assert_eq!(kz[5].to_string(), "Краков");
        // the hostile title is kept verbatim as text and is not a formula
        let evil = main.iter().find(|r| r[0].to_string().starts_with("=HYPERLINK")).expect("row present");
        assert!(matches!(evil[0], Data::String(_)), "{:?}", evil[0]);
        let mut wb2: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes.clone())).unwrap();
        let formulas = wb2.worksheet_formula("Объявления").unwrap();
        assert_eq!(formulas.rows().flatten().filter(|f| !f.is_empty()).count(), 0, "no formulas anywhere in the sheet");

        let ai = sheet_rows(&bytes, "AI-анализ");
        assert_eq!(ai.len(), 4, "header + 3 analysed listings");
        assert!(ai.iter().any(|r| r[2] == Data::String("Очень выгодное".into()) && r[1] == Data::Float(92.0)));
        let hist = sheet_rows(&bytes, "История цен");
        assert_eq!(hist.iter().filter(|r| r[0] == Data::String("Rower górski".into())).count(), 2, "both price points of the listing");
        let stats = sheet_rows(&bytes, "Статистика");
        let get = |k: &str| stats.iter().find(|r| r[0] == Data::String(k.into())).map(|r| r[1].clone()).unwrap();
        assert_eq!((get("Всего объявлений"), get("Оценено AI"), get("Шорт-лист (AI ≥ 80)"), get("Высокий риск затрат")), (Data::Float(4.0), Data::Float(3.0), Data::Float(2.0), Data::Float(1.0)));
        assert_eq!(get("Что экспортировано").to_string(), "Все объявления");
    }

    #[test]
    fn empty_selection_still_produces_a_valid_workbook() {
        let st = fixture();
        let r = req(Format::Xlsx, Mode::Selected, &["title", "ai"]);
        let bytes = render(&st, &r, &[]).unwrap();
        assert_eq!(sheet_rows(&bytes, "Объявления").len(), 1, "header only");
    }

    #[test]
    fn scope_limits_every_mode_to_the_given_searches() {
        let st = fixture();
        let n = |mode, scope: &[i64]| select(&st, &req(Format::Csv, mode, &["title"]), &ListingFilter::default(), scope).unwrap().len();
        assert_eq!(n(Mode::All, &[1]), 3, "search 1 (olx.pl) has three listings");
        assert_eq!(n(Mode::All, &[2]), 1);
        assert_eq!(n(Mode::All, &[]), 4);
        assert_eq!(n(Mode::Rated, &[1]), 1, "scope also applies to the AI modes");
        assert_eq!(n(Mode::WithoutAi, &[2]), 0);
    }

    #[test]
    fn an_unusable_url_degrades_to_a_plain_title_instead_of_failing_the_export() {
        let st = fixture();
        let mut rows = select(&st, &req(Format::Xlsx, Mode::All, &["title", "url"]), &ListingFilter::default(), &[]).unwrap();
        rows[0].url = format!("https://x/{}", "a".repeat(3000)); // longer than Excel's 2079-character limit
        rows[1].url = "not a url at all".into();
        let bytes = render(&st, &req(Format::Xlsx, Mode::All, &["title", "url"]), &rows).unwrap();
        let sheet = sheet_rows(&bytes, "Объявления");
        assert_eq!(sheet.len(), rows.len() + 1, "every listing is still exported");
        assert!(sheet[1][0].to_string().len() > 2, "title kept as text: {:?}", sheet[1][0]);
    }

    #[test]
    fn column_validation() {
        assert!(resolve_columns(&["nope".to_string()]).is_err());
        assert!(resolve_columns(&[]).is_err());
        assert_eq!(resolve_columns(&["price".into(), "title".into(), "price".into()]).unwrap(), ["price", "currency", "title"]);
        assert_eq!(resolve_columns(&["price".into(), "currency".into()]).unwrap(), ["price", "currency"], "explicit currency is not duplicated");
    }

    #[test]
    fn exports_do_not_drop_rows_the_view_would_truncate() {
        let st = Store::memory().unwrap();
        st.add_search(&Search { name: "s".into(), domain: "olx.pl".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        {
            let c = st.c();
            let tx = c.unchecked_transaction().unwrap();
            for i in 0..(listings::MAX_ROWS as i64 + 200) {
                tx.execute("INSERT INTO listings(search_id,listing_id,title,url,price,price_local,first_seen,notified,domain) VALUES(1,?1,'t','u',1,1,'2026-12-01T00:00:00Z',1,'olx.pl')", [i]).unwrap();
            }
            tx.commit().unwrap();
        }
        assert_eq!(st.query_listings(&ListingFilter::default()).unwrap().0.len(), listings::MAX_ROWS, "the view is capped");
        let r = req(Format::Csv, Mode::All, &["title"]);
        assert_eq!(select(&st, &r, &ListingFilter::default(), &[]).unwrap().len(), listings::MAX_ROWS + 200, "the export is not");
    }

    #[test]
    fn files_are_written_to_disk() {
        let st = fixture();
        let dir = tempfile::tempdir().unwrap();
        let (csv_p, xlsx_p) = (dir.path().join("a.csv"), dir.path().join("a.xlsx"));
        assert_eq!(export_to_file(&st, &req(Format::Csv, Mode::All, &["title", "price"]), &ListingFilter::default(), &[], &csv_p).unwrap(), 4);
        assert_eq!(export_to_file(&st, &req(Format::Xlsx, Mode::Rated, &["title"]), &ListingFilter::default(), &[], &xlsx_p).unwrap(), 2);
        let csv = std::fs::read(&csv_p).unwrap();
        assert_eq!(&csv[..3], &[0xEF, 0xBB, 0xBF]);
        assert!(String::from_utf8_lossy(&csv).contains("'=HYPERLINK"), "CSV formula neutralised");
        assert_eq!(&std::fs::read(&xlsx_p).unwrap()[..2], b"PK");
        assert!(export_to_file(&st, &req(Format::Csv, Mode::All, &["title"]), &ListingFilter::default(), &[], &dir.path().join("no/such/dir/x.csv")).is_err());
    }
}
