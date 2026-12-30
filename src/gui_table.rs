//! Rust-side table model for the "Найденные объявления" tab (Qt Bridge `QTableModel`).
//! Sorting, filtering and statistics are done in SQL/Rust; QML only draws the cells.
use crate::listings::{self, CellData, ListingFilter, Stats};
use qtbridge::QModelItem;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// One table cell. Field names become the QML role names of the delegate.
#[derive(Debug, Clone, Default, QModelItem)]
pub struct Cell {
    pub display: String,
    pub tooltip: String,
    pub tone: String,
    pub key: String,
}

impl From<CellData> for Cell {
    fn from(c: CellData) -> Self {
        Cell { display: c.display, tooltip: c.tooltip, tone: c.tone, key: c.key }
    }
}

const SETTING_COLUMNS: &str = "table.columns";
const SETTING_SORT: &str = "table.sort";

/// Rows of one page of the table.
pub const PAGE_ROWS: usize = crate::loader::PAGE as usize;

/// Key of the leading selection column (not a data column: it never appears in the column lists).
pub const SELECT_COLUMN: &str = "select";

fn default_columns() -> Vec<String> {
    listings::COLUMNS.iter().map(|c| c.0).filter(|k| !listings::OPTIONAL_COLUMNS.contains(k)).map(str::to_string).collect()
}

/// Keep only known keys, drop duplicates, never end up with zero columns.
pub fn sanitize_columns(keys: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let out: Vec<String> = keys.into_iter().filter(|k| listings::COLUMNS.iter().any(|c| c.0 == k) && seen.insert(k.clone())).collect();
    if out.is_empty() { default_columns() } else { out }
}

/// Text columns sort ascending first, numeric/date columns descending first.
fn default_desc(key: &str) -> bool {
    !matches!(key, "title" | "description" | "city" | "source" | "state" | "verdict" | "risks")
}

fn signature(rows: &[Vec<Cell>], columns: &[String]) -> u64 {
    let mut h = DefaultHasher::new();
    columns.hash(&mut h);
    for r in rows {
        for c in r {
            c.display.hash(&mut h);
            c.tooltip.hash(&mut h);
            c.tone.hash(&mut h);
            c.key.hash(&mut h);
        }
    }
    h.finish()
}

#[qtbridge::qobject(Base = QTableModel)]
pub mod listings_model {
    use super::*;
    use crate::core::Core;
    use qtbridge::{QTableModel, QTableModelBase, QmlObject};
    use std::sync::Arc;

    pub struct ListingsModel {
        core: Arc<Core>,
        columns: Vec<String>,
        /// Everything that matches (up to `MAX_ROWS`); the table shows `page` of it.
        rows: Vec<Vec<Cell>>,
        pending: Option<Vec<Vec<Cell>>>,
        page: usize,
        filter: ListingFilter,
        stats: Stats,
        signature: u64,
        sort_key: String,
        sort_desc: bool,
    }

    impl Default for ListingsModel {
        fn default() -> Self {
            let core = crate::gui::core();
            let columns = core
                .store
                .get_setting(SETTING_COLUMNS)
                .ok()
                .flatten()
                .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
                .map(sanitize_columns)
                .unwrap_or_else(default_columns);
            let (sort_key, sort_desc) = core
                .store
                .get_setting(SETTING_SORT)
                .ok()
                .flatten()
                .and_then(|s| s.split_once(':').map(|(k, d)| (k.to_string(), d == "desc")))
                .unwrap_or_else(|| ("date".into(), true));
            let mut m = Self {
                core,
                columns,
                rows: vec![],
                pending: None,
                page: 0,
                filter: ListingFilter::default(),
                stats: Stats::default(),
                signature: 0,
                sort_key,
                sort_desc,
            };
            m.run_query(true);
            m
        }
    }

    impl QTableModel for ListingsModel {
        type Item = Cell;

        fn row_count(&self) -> usize {
            self.page_rows().len()
        }
        fn column_count(&self) -> usize {
            self.columns.len() + 1 // + the leading selection column
        }
        fn get(&self, index: (usize, usize)) -> Option<&Cell> {
            self.page_rows().get(index.0)?.get(index.1)
        }
        fn reset_unnotified(&mut self) {
            if let Some(p) = self.pending.take() {
                self.rows = p;
            }
        }
    }

    impl ListingsModel {
        qproperty!("total", Read = get_total, Notify = stats_changed);
        qproperty!("analyzed", Read = get_analyzed, Notify = stats_changed);
        qproperty!("shortlist", Read = get_shortlist, Notify = stats_changed);
        qproperty!("high_risk", Read = get_high_risk, Notify = stats_changed);
        qproperty!("page", Read = get_page, Notify = page_changed);
        qproperty!("pages", Read = get_pages, Notify = page_changed);
        qproperty!("columns_json", Read = get_columns_json, Notify = columns_changed);
        qproperty!("sort_key", Read = get_sort_key, Notify = sort_changed);
        qproperty!("sort_desc", Read = get_sort_desc, Notify = sort_changed);

        pub fn get_total(&self) -> i32 {
            self.stats.total as i32
        }
        pub fn get_page(&self) -> i32 {
            self.page as i32 + 1
        }
        pub fn get_pages(&self) -> i32 {
            self.rows.len().div_ceil(PAGE_ROWS).max(1) as i32
        }
        fn page_rows(&self) -> &[Vec<Cell>] {
            let from = (self.page * PAGE_ROWS).min(self.rows.len());
            &self.rows[from..(from + PAGE_ROWS).min(self.rows.len())]
        }
        /// Show another page (from 1); a number outside the list goes to its nearest end.
        #[qslot]
        pub fn go_to_page(&mut self, page: i32) {
            let page = (page.max(1) as usize).min(self.get_pages() as usize) - 1;
            if page != self.page {
                self.page = page;
                self.reset();
            }
            self.page_changed();
        }

        pub fn get_analyzed(&self) -> i32 {
            self.stats.analyzed as i32
        }
        pub fn get_shortlist(&self) -> i32 {
            self.stats.shortlist as i32
        }
        pub fn get_high_risk(&self) -> i32 {
            self.stats.high_cost_risk as i32
        }
        pub fn get_sort_key(&self) -> String {
            self.sort_key.clone()
        }
        pub fn get_sort_desc(&self) -> bool {
            self.sort_desc
        }
        pub fn get_columns_json(&self) -> String {
            let v: Vec<_> = self.columns.iter().map(|k| serde_json::json!({"key": k, "label": listings::column_label(k)})).collect();
            serde_json::Value::Array(v).to_string()
        }

        #[qsignal]
        pub fn stats_changed(&mut self);
        #[qsignal]
        pub fn page_changed(&mut self);
        #[qsignal]
        pub fn columns_changed(&mut self);
        #[qsignal]
        pub fn sort_changed(&mut self);
        /// Result of a background export: `ok` + a message for the status bar.
        #[qsignal]
        pub fn export_done(&mut self, ok: bool, message: String);

        /// `[{key,label,visible}]` — every exportable column; visible = currently shown in the table.
        #[qslot]
        pub fn export_columns(&self) -> String {
            let v: Vec<_> = crate::export::all_columns()
                .into_iter()
                .map(|(k, l)| serde_json::json!({"key": k, "label": l, "visible": self.columns.iter().any(|c| c == k)}))
                .collect();
            serde_json::Value::Array(v).to_string()
        }

        /// Write the export in the background. `file_url` is what the save dialog returned (`file:///…`).
        #[qslot]
        pub fn export_to(&mut self, file_url: String, request_json: String) {
            let req: crate::export::Request = match serde_json::from_str(&request_json) {
                Ok(r) => r,
                Err(e) => return self.export_done(false, crate::i18n::trf("Некорректные параметры экспорта: {0}", &[&e])),
            };
            let path = path_from_url(&file_url, req.format);
            let (store, filter) = (self.core.store.clone(), self.filter.clone());
            let handle = self.get_thread_handle();
            crate::gui::rt().spawn_blocking(move || {
                let r = crate::export::export_to_file(&store, &req, &filter, &[], &path);
                handle.invoke_mut(move |m| match r {
                    Ok(n) => m.export_done(true, crate::i18n::trf("Экспортировано объявлений: {0} → {1}", &[&n, &path.display()])),
                    Err(e) => m.export_done(false, crate::i18n::trf("Экспорт не удался: {0}", &[&e])),
                });
            });
        }

        /// Re-read the database; the view is only reset when something visible changed
        /// (so a background poll does not wipe the user's selection).
        fn run_query(&mut self, force: bool) {
            self.filter.sort = self.sort_key.clone();
            self.filter.desc = self.sort_desc;
            let (rows, stats) = match self.core.store.query_listings(&self.filter) {
                Ok(x) => x,
                Err(e) => {
                    tracing::warn!("listings query: {e}");
                    return;
                }
            };
            let cells: Vec<Vec<Cell>> = rows
                .iter()
                .map(|r| {
                    let select = Cell { key: r.key(), ..Default::default() };
                    std::iter::once(select).chain(self.columns.iter().map(|c| Cell::from(listings::cell(r, c)))).collect()
                })
                .collect();
            let sig = signature(&cells, &self.columns);
            let stats_same = stats == self.stats;
            self.stats = stats;
            if !stats_same {
                self.stats_changed();
            }
            if !force && sig == self.signature {
                return;
            }
            self.signature = sig;
            // more rows never move the user to another page; fewer may leave the page empty
            self.page = self.page.min(cells.len().div_ceil(PAGE_ROWS).saturating_sub(1));
            self.pending = Some(cells);
            self.reset();
            self.page_changed();
        }

        #[qslot]
        pub fn refresh(&mut self) {
            self.run_query(false);
        }

        /// `ListingFilter` as JSON from the quick-filter bar.
        #[qslot]
        pub fn apply_filter(&mut self, json: String) {
            match serde_json::from_str::<ListingFilter>(&json) {
                Ok(f) => {
                    self.filter = f;
                    self.page = 0;
                    self.run_query(true);
                }
                Err(e) => tracing::warn!("bad filter json: {e}"),
            }
        }

        /// Click on a header: same column toggles direction, another one starts with its natural direction.
        #[qslot]
        pub fn set_sort(&mut self, key: String) {
            if key == self.sort_key {
                self.sort_desc = !self.sort_desc;
            } else {
                self.sort_desc = default_desc(&key);
                self.sort_key = key;
            }
            let _ = self.core.store.set_setting(SETTING_SORT, &format!("{}:{}", self.sort_key, if self.sort_desc { "desc" } else { "asc" }));
            self.sort_changed();
            self.page = 0;
            self.run_query(true);
        }

        /// `[{key,label,visible}]`: visible columns in their order, then the hidden ones.
        #[qslot]
        pub fn all_columns(&self) -> String {
            let mut v: Vec<serde_json::Value> = self.columns.iter().map(|k| serde_json::json!({"key": k, "label": listings::column_label(k), "visible": true})).collect();
            for (k, label) in listings::COLUMNS {
                if !self.columns.iter().any(|c| c == k) {
                    v.push(serde_json::json!({"key": k, "label": label, "visible": false}));
                }
            }
            serde_json::Value::Array(v).to_string()
        }

        /// Visible column keys in display order (JSON array of strings).
        #[qslot]
        pub fn set_columns(&mut self, json: String) {
            let Ok(keys) = serde_json::from_str::<Vec<String>>(&json) else { return };
            self.columns = sanitize_columns(keys);
            let _ = self.core.store.set_setting(SETTING_COLUMNS, &serde_json::to_string(&self.columns).unwrap_or_default());
            self.columns_changed();
            self.run_query(true);
        }

        /// Back to the default columns and sort order (also forgets the saved ones).
        #[qslot]
        pub fn reset_layout(&mut self) {
            for k in [SETTING_COLUMNS, SETTING_SORT, "table.widths"] {
                let _ = self.core.store.delete_setting(k);
            }
            self.columns = default_columns();
            self.sort_key = "date".into();
            self.sort_desc = true;
            self.columns_changed();
            self.sort_changed();
            self.run_query(true);
        }

        /// Keys of every listing in the current view (what "select all" selects), JSON array.
        #[qslot]
        pub fn all_keys(&self) -> String {
            let keys: Vec<&str> = self.rows.iter().filter_map(|r| r.first()).map(|c| c.key.as_str()).collect();
            serde_json::to_string(&keys).unwrap_or_default()
        }

        /// How many of the given keys are in the current view (the rest are selected but filtered out).
        #[qslot]
        pub fn count_in_view(&self, keys_json: String) -> i32 {
            let keys: Vec<String> = serde_json::from_str(&keys_json).unwrap_or_default();
            let view: std::collections::HashSet<&str> = self.rows.iter().filter_map(|r| r.first()).map(|c| c.key.as_str()).collect();
            keys.iter().filter(|k| view.contains(k.as_str())).count() as i32
        }

        #[qslot]
        pub fn row_key(&self, row: i32) -> String {
            usize::try_from(row).ok().and_then(|r| self.page_rows().get(r)).and_then(|r| r.first()).map(|c| c.key.clone()).unwrap_or_default()
        }

        /// Full details of one listing for the card (JSON), empty string when it is gone.
        #[qslot]
        pub fn details(&self, key: String) -> String {
            let Some((domain, id)) = key.rsplit_once(':').and_then(|(d, i)| Some((d, i.parse::<i64>().ok()?))) else { return String::new() };
            match self.core.store.listing_details(domain, id) {
                Ok(Some(d)) => card_json(&d, &crate::images::ImageSettings::load(&self.core.store)),
                _ => String::new(),
            }
        }

        /// Plain text for the clipboard: one block per selected listing (`keys_json` = JSON array of keys).
        #[qslot]
        pub fn copy_text(&self, keys_json: String) -> String {
            let keys: Vec<String> = serde_json::from_str(&keys_json).unwrap_or_default();
            let (rows, _) = crate::bulk::rows(&self.core.store, &keys);
            rows.iter()
                .map(|r| {
                    let price = listings::fmt_price(r.price, r.currency.as_deref());
                    let ai = r.ai.as_ref().map(|a| format!("\nAI: {} — {}", a.score, crate::verdict::Verdict::from_score(a.score).label())).unwrap_or_default();
                    format!("{}\n{} · {} · {}{}\n{}", r.title, price, r.city.clone().unwrap_or_default(), r.domain, ai, r.url)
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        }

        /// URLs of the given listings (JSON array in, JSON array out).
        #[qslot]
        pub fn urls(&self, keys_json: String) -> String {
            let keys: Vec<String> = serde_json::from_str(&keys_json).unwrap_or_default();
            serde_json::to_string(&crate::bulk::urls(&self.core.store, &keys).0).unwrap_or_default()
        }
    }
}

pub use listings_model::ListingsModel;

/// Card data as JSON. Picture addresses are included only when the user enabled them (`images`), and
/// only the validated first two; the raw photo list never reaches the interface.
pub fn card_json(d: &crate::listings::Details, images: &crate::images::ImageSettings) -> String {
    let (enabled, urls) = crate::images::for_card(images, &d.photos);
    let mut v = serde_json::to_value(d).unwrap_or_default();
    v["photos"] = serde_json::json!([]);
    v["row"]["photo"] = serde_json::Value::Null;
    v["images"] = serde_json::json!(urls);
    v["images_enabled"] = serde_json::json!(enabled);
    v["address"] = serde_json::json!(d.row.address);
    v.to_string()
}

/// `file:///home/u/My%20Files/x` → `/home/u/My Files/x`; a missing extension is added.
pub fn path_from_url(url: &str, format: crate::export::Format) -> std::path::PathBuf {
    let raw = url.strip_prefix("file://").unwrap_or(url);
    let decoded = urlencoding::decode(raw).map(|c| c.into_owned()).unwrap_or_else(|_| raw.to_string());
    let mut p = std::path::PathBuf::from(decoded);
    let ext = match format {
        crate::export::Format::Xlsx => "xlsx",
        crate::export::Format::Csv => "csv",
    };
    if p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()) != Some(ext.to_string()) {
        let mut name = p.file_name().map(|n| n.to_os_string()).unwrap_or_default();
        name.push(format!(".{ext}"));
        p.set_file_name(name);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_sanitized() {
        assert_eq!(sanitize_columns(vec!["price".into(), "nope".into(), "price".into(), "ai".into()]), vec!["price", "ai"]);
        assert_eq!(sanitize_columns(vec![]).len(), listings::COLUMNS.len() - listings::OPTIONAL_COLUMNS.len());
        assert_eq!(sanitize_columns(vec!["x".into()]), default_columns());
        assert_eq!(sanitize_columns(vec!["price_m2".into(), "vs_median".into()]), vec!["price_m2", "vs_median"], "the optional columns can be chosen");
    }

    #[test]
    fn card_gets_two_validated_urls_or_none_when_switched_off() {
        let row = crate::listings::Row { photo: Some("https://a.example.com/small.jpg".into()), ..Default::default() };
        let d = crate::listings::Details {
            row,
            photos: vec!["file:///etc/passwd".into(), "https://a.example.com/1.jpg".into(), "https://a.example.com/2.jpg".into(), "https://a.example.com/3.jpg".into()],
            history: vec![],
            description_text: String::new(),
            ai_history: vec![], flat: None,
        };
        let on: serde_json::Value = serde_json::from_str(&card_json(&d, &crate::images::ImageSettings { card: true, telegram: false })).unwrap();
        assert_eq!(on["images_enabled"], true);
        assert_eq!(on["images"], serde_json::json!(["https://a.example.com/1.jpg", "https://a.example.com/2.jpg"]), "IMG 1 and IMG 2, the unsafe one skipped");
        assert_eq!(on["photos"], serde_json::json!([]), "the raw list is not exposed");
        assert!(on["row"]["photo"].is_null());
        let off: serde_json::Value = serde_json::from_str(&card_json(&d, &crate::images::ImageSettings { card: false, telegram: true })).unwrap();
        assert_eq!((off["images_enabled"].clone(), off["images"].clone()), (serde_json::json!(false), serde_json::json!([])));
        assert!(!off.to_string().contains("a.example.com"), "switched off: no picture address anywhere in the card data");
    }

    #[test]
    fn save_dialog_urls_become_paths() {
        use crate::export::Format::{Csv, Xlsx};
        assert_eq!(path_from_url("file:///home/u/My%20Files/%D0%BE%D1%82%D1%87%D1%91%D1%82.xlsx", Xlsx), std::path::PathBuf::from("/home/u/My Files/отчёт.xlsx"));
        assert_eq!(path_from_url("file:///tmp/data", Csv), std::path::PathBuf::from("/tmp/data.csv"), "extension added");
        assert_eq!(path_from_url("file:///tmp/data.CSV", Csv), std::path::PathBuf::from("/tmp/data.CSV"), "extension check is case-insensitive");
        assert_eq!(path_from_url("/tmp/x.csv", Xlsx), std::path::PathBuf::from("/tmp/x.csv.xlsx"), "wrong extension is not silently kept");
    }

    #[test]
    fn natural_sort_directions() {
        assert!(default_desc("date") && default_desc("ai") && default_desc("price"));
        assert!(!default_desc("title") && !default_desc("city"));
    }

    #[test]
    fn signature_changes_with_content_and_columns() {
        let c = |t: &str| Cell { display: t.into(), ..Default::default() };
        let cols = vec!["title".to_string()];
        let a = signature(&[vec![c("a")]], &cols);
        assert_eq!(a, signature(&[vec![c("a")]], &cols));
        assert_ne!(a, signature(&[vec![c("b")]], &cols));
        assert_ne!(a, signature(&[vec![c("a")]], &["price".to_string()]));
    }
}
