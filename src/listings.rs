//! "Found listings" workspace: one deduplicated row per (domain, listing id) across all searches,
//! with quick filters, sorting, statistics and the text shown in table cells.
//! AI columns are read from `ai_analysis`; nothing is shown (and nothing is invented) for ads
//! that were not analysed.
use crate::store::Store;
use crate::verdict::{cost_level_label, Verdict, SHORTLIST_MIN};
use anyhow::Result;
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

/// Hard cap for rows pulled from SQLite in one query.
const FETCH_CAP: i64 = 20_000;
/// Row cap for exports (well below Excel's 1 048 576).
const EXPORT_FETCH_CAP: i64 = 500_000;
/// Rows handed to the view (the stats still describe the whole filtered set).
pub const MAX_ROWS: usize = 5_000;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ListingFilter {
    #[serde(default)]
    pub text: String,
    pub min_ai: Option<i64>,
    /// Verdict key (`good`, `high_risk`, …).
    pub verdict: Option<String>,
    #[serde(default)]
    pub only_analyzed: bool,
    /// Listings that have no AI analysis yet.
    #[serde(default)]
    pub without_ai: bool,
    /// AI score ≥ 80.
    #[serde(default)]
    pub only_rated: bool,
    /// `new` / `used`.
    pub state: Option<String>,
    #[serde(default)]
    pub exchange_only: bool,
    #[serde(default)]
    pub high_cost_risk: bool,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
    pub search_id: Option<i64>,
    /// Restrict to these searches (a chat sees only the searches assigned to it).
    #[serde(default)]
    pub search_ids: Vec<i64>,
    #[serde(default)]
    pub favorites_only: bool,
    /// Workflow status key (`watch`, `contacted`, …).
    pub status: Option<String>,
    #[serde(default)]
    pub sort: String,
    #[serde(default)]
    pub desc: bool,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Ai {
    pub score: i64,
    pub verdict: String,
    pub summary: String,
    pub pros: Vec<String>,
    pub risks: Vec<String>,
    pub hidden_costs: Vec<String>,
    pub cost_level: String,
    pub confidence: f64,
    pub analyzed_at: String,
    pub model: String,
    /// What produced the analysis (JSON: provider, profile, parameters, duration); empty for old analyses.
    pub meta: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Row {
    pub domain: String,
    pub listing_id: i64,
    pub search_id: i64,
    pub title: String,
    pub url: String,
    pub price: Option<f64>,
    pub currency: Option<String>,
    pub price_local: Option<f64>,
    pub state: Option<String>,
    pub exchange: Option<bool>,
    pub business: Option<bool>,
    pub seller: Option<String>,
    pub description: String,
    pub city: Option<String>,
    /// District or street, when the ad states it.
    pub address: Option<String>,
    pub created: Option<String>,
    /// When the seller renewed the ad.
    pub refreshed: Option<String>,
    /// Page views, as the site counts them (not a sign of demand).
    pub views: Option<i64>,
    pub seller_since: Option<String>,
    /// The user has opened the listing here.
    pub viewed: bool,
    pub first_seen: String,
    pub photo: Option<String>,
    pub first_price: Option<f64>,
    pub history_points: i64,
    pub favorite: bool,
    /// Workflow status, one of [`STATUSES`].
    pub status: String,
    /// The ad's own parameters (rooms, area, floor, brand…) as `(name, value)`.
    pub attrs: Vec<(String, String)>,
    pub ai: Option<Ai>,
}

/// Workflow statuses a user can put on a listing (global, like favourites).
pub const STATUSES: &[&str] = &["new", "watch", "contacted", "rejected", "done"];

pub fn status_label(s: &str) -> String {
    crate::i18n::tr(match s {
        "watch" => "Наблюдаю",
        "contacted" => "Связался",
        "rejected" => "Отклонено",
        "done" => "Завершено",
        _ => "Новое",
    })
}

impl Row {
    pub fn key(&self) -> String {
        format!("{}:{}", self.domain, self.listing_id)
    }
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct Stats {
    pub total: i64,
    pub analyzed: i64,
    pub shortlist: i64,
    pub high_cost_risk: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Details {
    pub row: Row,
    pub photos: Vec<String>,
    pub history: Vec<(String, Option<f64>)>,
    pub description_text: String,
    /// Earlier analyses, newest first.
    pub ai_history: Vec<crate::ai::queue::PastAnalysis>,
}

/// Tiny WHERE builder: every user value is a bound parameter, never spliced into SQL.
#[derive(Default)]
struct Where {
    conds: Vec<String>,
    args: Vec<Value>,
}
impl Where {
    fn raw(&mut self, c: &str) {
        self.conds.push(c.to_string());
    }
    fn bind(&mut self, c: &str, v: Value) {
        self.args.push(v);
        self.conds.push(c.replace('?', &format!("?{}", self.args.len())));
    }
}

fn order_expr(key: &str) -> &'static str {
    match key {
        "title" => "l.title COLLATE NOCASE",
        "price" => "l.price_local",
        "state" => "l.state",
        "exchange" => "l.exchange",
        "ai" | "verdict" => "a.score",
        "description" => "l.description COLLATE NOCASE",
        "risks" => "a.risks",
        "hidden_costs" => "CASE a.cost_level WHEN 'low' THEN 1 WHEN 'medium' THEN 2 WHEN 'high' THEN 3 END",
        "city" => "l.city COLLATE NOCASE",
        "price_history" => "(l.price - fp)",
        "source" => "l.domain",
        "status" => "st",
        _ => "datetime(COALESCE(l.created, l.first_seen))", // "date" and default
    }
}

const SELECT: &str = "SELECT l.domain, l.listing_id, l.search_id, l.title, l.url, l.price, l.currency, l.price_local, l.state, l.exchange, l.business,
    l.seller, COALESCE(l.description,''), l.city, l.created, l.first_seen, l.photo,
    (SELECT ph.price FROM price_history ph WHERE ph.search_id=l.search_id AND ph.listing_id=l.listing_id AND ph.price IS NOT NULL ORDER BY ph.at ASC, ph.rowid ASC LIMIT 1) AS fp,
    (SELECT COUNT(*) FROM price_history ph WHERE ph.search_id=l.search_id AND ph.listing_id=l.listing_id AND ph.price IS NOT NULL) AS hn,
    a.score, a.verdict, a.summary, a.pros, a.risks, a.hidden_costs, a.cost_level, a.confidence, a.analyzed_at, a.model,
    EXISTS(SELECT 1 FROM favorites fv WHERE fv.domain IS l.domain AND fv.listing_id = l.listing_id) AS fav,
    COALESCE((SELECT m.status FROM listing_meta m WHERE m.domain IS l.domain AND m.listing_id = l.listing_id), 'new') AS st,
    a.meta, l.attrs, l.address, l.refreshed, l.views, l.seller_since,
    EXISTS(SELECT 1 FROM listing_meta m WHERE m.domain IS l.domain AND m.listing_id = l.listing_id AND m.viewed_at IS NOT NULL)
  FROM listings l
  LEFT JOIN ai_analysis a ON a.domain IS l.domain AND a.listing_id = l.listing_id";

fn json_list(s: Option<String>) -> Vec<String> {
    s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn map_row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let score: Option<i64> = r.get(19)?;
    let ai = match score {
        Some(score) => Some(Ai {
            score,
            verdict: r.get(20)?,
            summary: r.get(21)?,
            pros: json_list(r.get(22)?),
            risks: json_list(r.get(23)?),
            hidden_costs: json_list(r.get(24)?),
            cost_level: r.get(25)?,
            confidence: r.get(26)?,
            analyzed_at: r.get(27)?,
            model: r.get(28)?,
            meta: r.get::<_, Option<String>>(31)?.unwrap_or_default(),
        }),
        None => None,
    };
    Ok(Row {
        domain: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
        listing_id: r.get(1)?,
        search_id: r.get(2)?,
        title: r.get(3)?,
        url: r.get(4)?,
        price: r.get(5)?,
        currency: r.get(6)?,
        price_local: r.get(7)?,
        state: r.get(8)?,
        exchange: r.get::<_, Option<i64>>(9)?.map(|v| v != 0),
        business: r.get::<_, Option<i64>>(10)?.map(|v| v != 0),
        seller: r.get(11)?,
        description: r.get(12)?,
        city: r.get(13)?,
        created: r.get(14)?,
        first_seen: r.get(15)?,
        photo: r.get(16)?,
        first_price: r.get(17)?,
        history_points: r.get(18)?,
        favorite: r.get::<_, i64>(29)? != 0,
        status: r.get(30)?,
        attrs: r.get::<_, Option<String>>(32)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(),
        address: r.get(33)?,
        refreshed: r.get(34)?,
        views: r.get(35)?,
        seller_since: r.get(36)?,
        viewed: r.get(37)?,
        ai,
    })
}

impl Store {
    /// Filtered, sorted rows (at most [`MAX_ROWS`]) and statistics over the *whole* filtered set.
    pub fn query_listings(&self, f: &ListingFilter) -> Result<(Vec<Row>, Stats)> {
        self.query_listings_capped(f, FETCH_CAP, MAX_ROWS)
    }

    /// Every matching row (exports must not silently drop listings the view would truncate).
    pub fn query_listings_all(&self, f: &ListingFilter) -> Result<Vec<Row>> {
        Ok(self.query_listings_capped(f, EXPORT_FETCH_CAP, usize::MAX)?.0)
    }

    fn query_listings_capped(&self, f: &ListingFilter, fetch_cap: i64, view_cap: usize) -> Result<(Vec<Row>, Stats)> {
        let mut w = Where::default();
        // One row per ad. When a single search is selected, the "latest row" is picked among that
        // search's rows, so an ad found by several searches is still shown under each of them.
        match f.search_id {
            Some(v) => {
                w.bind("l.search_id = ?", Value::Integer(v));
                w.raw("l.rowid = (SELECT MAX(x.rowid) FROM listings x WHERE x.domain IS l.domain AND x.listing_id = l.listing_id AND x.search_id = l.search_id)");
            }
            None if !f.search_ids.is_empty() => {
                let ids = f.search_ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
                w.raw(&format!("l.search_id IN ({ids})"));
                w.raw(&format!("l.rowid = (SELECT MAX(x.rowid) FROM listings x WHERE x.domain IS l.domain AND x.listing_id = l.listing_id AND x.search_id IN ({ids}))"));
            }
            None => w.raw("l.rowid = (SELECT MAX(x.rowid) FROM listings x WHERE x.domain IS l.domain AND x.listing_id = l.listing_id)"),
        }
        // Excluded ("deleted") listings leave every list; their history stays in the database.
        w.raw("NOT EXISTS(SELECT 1 FROM listing_meta x WHERE x.domain IS l.domain AND x.listing_id = l.listing_id AND x.excluded = 1)");
        if let Some(st) = f.status.as_deref().filter(|s| STATUSES.contains(s)) {
            w.bind("COALESCE((SELECT m.status FROM listing_meta m WHERE m.domain IS l.domain AND m.listing_id = l.listing_id), 'new') = ?", Value::Text(st.into()));
        }
        if f.favorites_only {
            w.raw("EXISTS(SELECT 1 FROM favorites fv WHERE fv.domain IS l.domain AND fv.listing_id = l.listing_id)");
        }
        if let Some(v) = f.min_ai {
            w.bind("a.score >= ?", Value::Integer(v));
        }
        if let Some((lo, hi)) = f.verdict.as_deref().and_then(Verdict::range_of) {
            w.bind("a.score >= ?", Value::Integer(lo));
            w.bind("a.score <= ?", Value::Integer(hi));
        }
        if f.only_rated {
            w.bind("a.score >= ?", Value::Integer(SHORTLIST_MIN));
        }
        if f.only_analyzed {
            w.raw("a.score IS NOT NULL");
        }
        if f.without_ai {
            w.raw("a.score IS NULL");
        }
        if let Some(s) = f.state.as_deref().filter(|s| matches!(*s, "new" | "used")) {
            w.bind("l.state = ?", Value::Text(s.into()));
        }
        if f.exchange_only {
            w.raw("l.exchange = 1");
        }
        if f.high_cost_risk {
            w.raw("a.cost_level = 'high'");
        }
        if let Some(v) = f.min_price {
            w.bind("l.price_local >= ?", Value::Real(v));
        }
        if let Some(v) = f.max_price {
            w.bind("l.price_local <= ?", Value::Real(v));
        }
        let expr = order_expr(&f.sort);
        let dir = if f.desc { "DESC" } else { "ASC" };
        let sql = format!(
            "{SELECT} WHERE {} ORDER BY ({expr}) IS NULL, {expr} {dir}, l.rowid DESC LIMIT {fetch_cap}",
            w.conds.join(" AND ")
        );
        let c = self.c();
        let mut st = c.prepare(&sql)?;
        let mut rows: Vec<Row> = st.query_map(rusqlite::params_from_iter(w.args), map_row)?.collect::<std::result::Result<_, _>>()?;
        drop(st);
        drop(c);

        // Text search is done here: SQLite's LIKE is only case-insensitive for ASCII, not Cyrillic.
        let t = crate::text::fold(f.text.trim());
        if !t.is_empty() {
            rows.retain(|r| {
                crate::text::fold(&r.title).contains(&t) || crate::text::fold(&r.description).contains(&t) || r.city.as_deref().is_some_and(|c| crate::text::fold(c).contains(&t))
            });
        }
        let stats = Stats {
            total: rows.len() as i64,
            analyzed: rows.iter().filter(|r| r.ai.is_some()).count() as i64,
            shortlist: rows.iter().filter(|r| r.ai.as_ref().is_some_and(|a| a.score >= SHORTLIST_MIN)).count() as i64,
            high_cost_risk: rows.iter().filter(|r| r.ai.as_ref().is_some_and(|a| a.cost_level == "high")).count() as i64,
        };
        rows.truncate(view_cap);
        Ok((rows, stats))
    }

    /// Latest row of one listing (any search that found it).
    pub fn listing_row(&self, domain: &str, listing_id: i64) -> Result<Option<Row>> {
        use rusqlite::OptionalExtension;
        let c = self.c();
        Ok(c.query_row(&format!("{SELECT} WHERE l.domain IS ?1 AND l.listing_id = ?2 ORDER BY l.rowid DESC LIMIT 1"), rusqlite::params![domain, listing_id], map_row).optional()?)
    }

    /// The newest listings of all searches, each once and without those the user deleted.
    pub fn newest_listings(&self, limit: usize) -> Result<Vec<Row>> {
        let c = self.c();
        let mut st = c.prepare(&format!(
            "{SELECT} WHERE l.rowid IN (SELECT MAX(x.rowid) FROM listings x GROUP BY x.domain, x.listing_id ORDER BY 1 DESC LIMIT ?1)
             AND NOT EXISTS(SELECT 1 FROM listing_meta m WHERE m.domain IS l.domain AND m.listing_id=l.listing_id AND m.excluded=1)"
        ))?;
        let v = st.query_map([limit as i64], map_row)?.collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }

    /// A listing as seen by the given searches only (a chat must not read other chats' data).
    pub fn listing_in_scope(&self, domain: &str, listing_id: i64, scope: &[i64]) -> Result<Option<Row>> {
        use rusqlite::OptionalExtension;
        if scope.is_empty() {
            return Ok(None);
        }
        let ids = scope.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let c = self.c();
        Ok(c.query_row(&format!("{SELECT} WHERE l.domain IS ?1 AND l.listing_id = ?2 AND l.search_id IN ({ids}) ORDER BY l.rowid DESC LIMIT 1"), rusqlite::params![domain, listing_id], map_row).optional()?)
    }

    /// Marketplaces on which a listing id exists within the given searches.
    pub fn domains_of_listing(&self, listing_id: i64, scope: &[i64]) -> Result<Vec<String>> {
        if scope.is_empty() {
            return Ok(vec![]);
        }
        let ids = scope.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let c = self.c();
        let mut st = c.prepare(&format!("SELECT DISTINCT COALESCE(domain,'') FROM listings WHERE listing_id=?1 AND search_id IN ({ids}) ORDER BY 1"))?;
        let v = st.query_map([listing_id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }

    pub fn price_history_of(&self, search_id: i64, listing_id: i64) -> Result<Vec<(String, Option<f64>)>> {
        let c = self.c();
        let mut st = c.prepare("SELECT at, price FROM price_history WHERE search_id=?1 AND listing_id=?2 ORDER BY at ASC, rowid ASC")?;
        let v = st.query_map(rusqlite::params![search_id, listing_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }

    pub fn listing_details(&self, domain: &str, listing_id: i64) -> Result<Option<Details>> {
        let Some(row) = self.listing_row(domain, listing_id)? else { return Ok(None) };
        let c = self.c();
        let photos: Option<String> =
            c.query_row("SELECT photos FROM listings WHERE rowid=(SELECT MAX(rowid) FROM listings WHERE domain IS ?1 AND listing_id=?2)", rusqlite::params![domain, listing_id], |r| r.get(0))?;
        let mut st = c.prepare("SELECT at, price FROM price_history WHERE search_id=?1 AND listing_id=?2 ORDER BY at ASC, rowid ASC")?;
        let history = st.query_map(rusqlite::params![row.search_id, listing_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?;
        let description_text = strip_html(&row.description);
        let mut photos = json_list(photos);
        if photos.is_empty() {
            photos.extend(row.photo.clone());
        }
        drop(st);
        drop(c); // the store has one connection
        let ai_history = self.ai_history(domain, listing_id, crate::ai::queue::HISTORY_LIMIT)?;
        Ok(Some(Details { row, photos, history, description_text, ai_history }))
    }

    /// Toggle a favourite; returns the new state.
    pub fn fav_toggle(&self, domain: &str, listing_id: i64) -> Result<bool> {
        let c = self.c();
        let removed = c.execute("DELETE FROM favorites WHERE domain=?1 AND listing_id=?2", rusqlite::params![domain, listing_id])?;
        if removed > 0 {
            return Ok(false);
        }
        c.execute("INSERT INTO favorites(domain,listing_id,added_at) VALUES(?1,?2,?3)", rusqlite::params![domain, listing_id, chrono::Utc::now().to_rfc3339()])?;
        Ok(true)
    }

    /// Add or remove a favourite explicitly (idempotent); the bulk actions use this, not the toggle.
    pub fn fav_set(&self, domain: &str, listing_id: i64, on: bool) -> Result<()> {
        let c = self.c();
        if on {
            c.execute("INSERT OR IGNORE INTO favorites(domain,listing_id,added_at) VALUES(?1,?2,?3)", rusqlite::params![domain, listing_id, chrono::Utc::now().to_rfc3339()])?;
        } else {
            c.execute("DELETE FROM favorites WHERE domain=?1 AND listing_id=?2", rusqlite::params![domain, listing_id])?;
        }
        Ok(())
    }

    /// Set the workflow status of a listing that exists in the database.
    pub fn set_status(&self, domain: &str, listing_id: i64, status: &str) -> Result<()> {
        anyhow::ensure!(STATUSES.contains(&status), "unknown status {status}");
        let c = self.c();
        anyhow::ensure!(Self::listing_exists(&c, domain, listing_id)?, "listing not found");
        c.execute(
            "INSERT INTO listing_meta(domain,listing_id,status,excluded,updated_at) VALUES(?1,?2,?3,0,?4)
             ON CONFLICT(domain,listing_id) DO UPDATE SET status=excluded.status, updated_at=excluded.updated_at",
            rusqlite::params![domain, listing_id, status, chrono::Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Exclude ("delete") or restore a listing: excluded ones vanish from lists and searches ignore them.
    pub fn set_excluded(&self, domain: &str, listing_id: i64, excluded: bool) -> Result<()> {
        let c = self.c();
        anyhow::ensure!(Self::listing_exists(&c, domain, listing_id)?, "listing not found");
        c.execute(
            "INSERT INTO listing_meta(domain,listing_id,status,excluded,updated_at) VALUES(?1,?2,'new',?3,?4)
             ON CONFLICT(domain,listing_id) DO UPDATE SET excluded=excluded.excluded, updated_at=excluded.updated_at",
            rusqlite::params![domain, listing_id, excluded as i64, chrono::Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Number of excluded listings (shown in Settings next to the "restore" button).
    pub fn excluded_count(&self) -> Result<i64> {
        Ok(self.c().query_row("SELECT COUNT(*) FROM listing_meta WHERE excluded=1", [], |r| r.get(0))?)
    }

    /// Bring every excluded listing back.
    pub fn restore_excluded(&self) -> Result<usize> {
        Ok(self.c().execute("UPDATE listing_meta SET excluded=0, updated_at=?1 WHERE excluded=1", [chrono::Utc::now().to_rfc3339()])?)
    }

    fn listing_exists(c: &rusqlite::Connection, domain: &str, listing_id: i64) -> Result<bool> {
        Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM listings WHERE domain IS ?1 AND listing_id=?2)", rusqlite::params![domain, listing_id], |r| r.get::<_, i64>(0))? != 0)
    }

    pub fn delete_setting(&self, key: &str) -> Result<()> {
        self.c().execute("DELETE FROM settings WHERE key=?1", [key])?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self.c().query_row("SELECT value FROM settings WHERE key=?1", [key], |r| r.get(0)).optional()?)
    }
    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.c().execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2", [key, value])?;
        Ok(())
    }
}

// ---------------------------------------------------------------- table presentation

/// `(key, Russian header)` — order is the default column order.
pub const COLUMNS: &[(&str, &str)] = &[
    ("title", "Название"),
    ("price", "Цена"),
    ("state", "Состояние"),
    ("exchange", "Обмен"),
    ("ai", "AI"),
    ("verdict", "Вердикт"),
    ("description", "Описание"),
    ("risks", "Риски"),
    ("hidden_costs", "Скрытые затраты"),
    ("city", "Город"),
    ("date", "Дата"),
    ("price_history", "История цены"),
    ("source", "Источник"),
    ("status", "Статус"),
];

pub fn column_label(key: &str) -> String {
    COLUMNS.iter().find(|c| c.0 == key).map(|c| crate::i18n::tr(c.1)).unwrap_or_default()
}

/// One table cell: shown text, hover text, a colour hint for the delegate and the row identity.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CellData {
    pub display: String,
    pub tooltip: String,
    /// "" | "good" | "info" | "warn" | "bad"
    pub tone: String,
    /// `domain:listing_id`
    pub key: String,
}

pub fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in s.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let t = tag.trim().trim_start_matches('/').to_lowercase();
                if t.starts_with("br") || t == "p" || t == "li" {
                    out.push('\n');
                }
            }
            c if in_tag => tag.push(c),
            c => out.push(c),
        }
    }
    let out = out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

fn group_thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(ch);
    }
    if n < 0 { format!("-{out}") } else { out }
}

pub fn fmt_price(p: Option<f64>, cur: Option<&str>) -> String {
    match p {
        None => "—".into(),
        Some(p) => {
            let num = if p.fract() == 0.0 { group_thousands(p as i64) } else { format!("{p:.2}") };
            format!("{num} {}", cur.unwrap_or("")).trim().to_string()
        }
    }
}

pub fn state_label(s: Option<&str>) -> String {
    match s {
        Some("new") => crate::i18n::tr("Новый"),
        Some("used") => crate::i18n::tr("Б.У."),
        Some("damaged") => crate::i18n::tr("Повреждённый"),
        Some("refurbished") => crate::i18n::tr("Восстановленный"),
        _ => "—".into(),
    }
}

pub fn fmt_date(s: Option<&str>) -> String {
    s.and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d| d.format("%d.%m.%Y %H:%M").to_string()).unwrap_or_else(|| "—".into())
}

fn ai_tone(score: i64) -> &'static str {
    match score {
        80.. => "good",
        60..=79 => "info",
        _ => "bad",
    }
}

fn truncate(s: &str, n: usize) -> String {
    let one_line = s.replace('\n', " ");
    if one_line.chars().count() <= n { one_line } else { format!("{}…", one_line.chars().take(n).collect::<String>().trim_end()) }
}

/// Multi-line explanation shown when hovering the AI score.
pub fn ai_tooltip(a: &Ai) -> String {
    let mut t = format!("{} — {}\n{}", a.score, Verdict::from_score(a.score).label(), a.summary);
    let list = |title: &str, v: &[String]| if v.is_empty() { String::new() } else { format!("\n{}:\n• {}", crate::i18n::tr(title), v.join("\n• ")) };
    t += &list("Преимущества", &a.pros);
    t += &list("Риски", &a.risks);
    t += &format!("\n{}: {}\n{}: {:.0}%", crate::i18n::tr("Скрытые затраты"), cost_level_label(&a.cost_level).to_lowercase(), crate::i18n::tr("Уверенность модели"), a.confidence * 100.0);
    t
}

pub fn cell(r: &Row, col: &str) -> CellData {
    let mut c = CellData { key: r.key(), ..Default::default() };
    match col {
        "title" => {
            c.display = if r.favorite { format!("⭐ {}", r.title) } else { r.title.clone() };
            c.tooltip = r.title.clone();
        }
        "price" => {
            c.display = fmt_price(r.price, r.currency.as_deref());
            if r.price_local.is_some() && r.price_local != r.price {
                c.tooltip = crate::i18n::trf("≈ {0} (в местной валюте)", &[&fmt_price(r.price_local, None)]);
            }
        }
        "state" => c.display = state_label(r.state.as_deref()),
        "exchange" => {
            c.display = crate::i18n::tr(match r.exchange {
                Some(true) => "Да",
                Some(false) => "Нет",
                None => "Неизвестно",
            });
            if r.exchange == Some(true) {
                c.tone = "info".into();
            }
        }
        "ai" => match &r.ai {
            Some(a) => {
                c.display = a.score.to_string();
                c.tone = ai_tone(a.score).into();
                c.tooltip = ai_tooltip(a);
            }
            None => {
                c.display = "—".into();
                c.tooltip = crate::i18n::tr("Объявление ещё не анализировалось");
            }
        },
        "verdict" => {
            if let Some(a) = &r.ai {
                c.display = Verdict::from_score(a.score).label();
                c.tone = ai_tone(a.score).into();
                c.tooltip = a.summary.clone();
            } else {
                c.display = "—".into();
            }
        }
        "description" => {
            let text = strip_html(&r.description);
            c.display = if text.is_empty() { "—".into() } else { truncate(&text, 140) };
            c.tooltip = truncate(&text, 600);
        }
        "risks" => match &r.ai {
            Some(a) if !a.risks.is_empty() => {
                c.display = a.risks.join("; ");
                c.tooltip = format!("• {}", a.risks.join("\n• "));
            }
            Some(_) => c.display = crate::i18n::tr("не выявлены"),
            None => c.display = "—".into(),
        },
        "hidden_costs" => match &r.ai {
            Some(a) => {
                c.display = cost_level_label(&a.cost_level);
                c.tone = match a.cost_level.as_str() {
                    "high" => "bad",
                    "medium" => "warn",
                    _ => "",
                }
                .into();
                if !a.hidden_costs.is_empty() {
                    c.tooltip = format!("• {}", a.hidden_costs.join("\n• "));
                }
            }
            None => c.display = "—".into(),
        },
        "city" => c.display = r.city.clone().unwrap_or_else(|| "—".into()),
        "date" => c.display = fmt_date(r.created.as_deref().or(Some(r.first_seen.as_str()))),
        "price_history" => match (r.first_price, r.price) {
            (Some(first), Some(now)) if r.history_points > 1 && (first - now).abs() > f64::EPSILON => {
                let pct = (now - first) / first * 100.0;
                c.display = format!("{} → {} ({:+.0}%)", fmt_price(Some(first), None), fmt_price(Some(now), None), pct);
                c.tone = if now < first { "good" } else { "bad" }.into();
                c.tooltip = crate::i18n::trf("Изменений цены: {0}", &[&(r.history_points - 1)]);
            }
            _ => c.display = "—".into(),
        },
        "source" => c.display = r.domain.clone(),
        "status" => {
            c.display = status_label(&r.status);
            c.tone = match r.status.as_str() {
                "watch" => "info",
                "contacted" => "warn",
                "rejected" => "bad",
                "done" => "good",
                _ => "",
            }
            .into();
        }
        _ => {}
    }
    c
}

#[cfg(test)]
pub(crate) fn test_fixture() -> Store {
    tests::fixture()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Search;

    /// Store with two searches (olx.pl and olx.kz) and a handful of listings + AI rows.
    pub(super) fn fixture() -> Store {
        let st = Store::memory().unwrap();
        for (name, domain) in [("a", "olx.pl"), ("b", "olx.kz"), ("c", "olx.pl")] {
            st.add_search(&Search { name: name.into(), domain: domain.into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        }
        let c = st.c();
        let ins = |sid: i64, id: i64, title: &str, price: f64, state: &str, ex: Option<i64>, city: &str, created: &str| {
            c.execute(
                "INSERT INTO listings(search_id,listing_id,title,url,price,currency,price_local,city,created,first_seen,notified,domain,state,exchange,description)
                 VALUES(?1,?2,?3,'https://x/'||?2,?4,'PLN',?4,?5,?6,?6,1,(SELECT domain FROM searches WHERE id=?1),?7,?8,'<b>Opis</b><br>tekst')",
                rusqlite::params![sid, id, title, price, city, created, state, ex],
            )
            .unwrap();
        };
        ins(1, 1, "Велосипед горный", 500.0, "used", None, "Краков", "2026-12-01T10:00:00+01:00");
        ins(1, 2, "Rower miejski", 900.0, "new", Some(1), "Warszawa", "2026-12-03T10:00:00+01:00");
        ins(1, 3, "Rower dziecięcy", 150.0, "used", None, "Łódź", "2026-12-02T10:00:00+01:00");
        ins(3, 3, "Rower dziecięcy", 150.0, "used", None, "Łódź", "2026-12-02T10:00:00+01:00"); // same ad found by another olx.pl search
        ins(2, 9, "Bike kz", 40000.0, "new", None, "Алматы", "2026-12-04T10:00:00+05:00");
        let ai = |domain: &str, id: i64, score: i64, cost: &str| {
            c.execute(
                "INSERT INTO ai_analysis(domain,listing_id,score,verdict,summary,pros,risks,hidden_costs,cost_level,confidence,analyzed_at,model)
                 VALUES(?1,?2,?3,'x','Кратко','[\"Цена ниже рынка\"]','[\"Нет гарантии\"]','[\"Доставка\"]',?4,0.8,'2026-12-05T00:00:00Z','m')",
                rusqlite::params![domain, id, score, cost],
            )
            .unwrap();
        };
        ai("olx.pl", 2, 92, "low");
        ai("olx.pl", 1, 55, "high");
        ai("olx.kz", 9, 81, "medium");
        drop(c);
        st
    }

    fn q(st: &Store, f: ListingFilter) -> (Vec<i64>, Stats) {
        let (rows, s) = st.query_listings(&f).unwrap();
        (rows.iter().map(|r| r.listing_id).collect(), s)
    }

    #[test]
    fn dedups_across_searches_and_computes_stats() {
        let st = fixture();
        let (ids, s) = q(&st, ListingFilter { sort: "date".into(), desc: true, ..Default::default() });
        assert_eq!(ids, vec![9, 2, 3, 1], "ad 3 appears once; newest first (timezone-aware)");
        assert_eq!(s, Stats { total: 4, analyzed: 3, shortlist: 2, high_cost_risk: 1 });
    }

    #[test]
    fn quick_filters_and_stats_follow_the_filter() {
        let st = fixture();
        let (ids, s) = q(&st, ListingFilter { only_rated: true, ..Default::default() });
        assert_eq!(s.total, 2);
        assert!(ids.contains(&2) && ids.contains(&9));
        assert_eq!(s.shortlist, 2, "stats are recomputed for the filtered set");
        assert_eq!(q(&st, ListingFilter { min_ai: Some(60), ..Default::default() }).0.len(), 2);
        assert_eq!(q(&st, ListingFilter { verdict: Some("high_risk".into()), ..Default::default() }).0.len(), 0);
        assert_eq!(q(&st, ListingFilter { verdict: Some("neutral".into()), ..Default::default() }).0, vec![1]);
        assert_eq!(q(&st, ListingFilter { only_analyzed: true, ..Default::default() }).1.total, 3);
        assert_eq!(q(&st, ListingFilter { high_cost_risk: true, ..Default::default() }).0, vec![1]);
        assert_eq!(q(&st, ListingFilter { state: Some("new".into()), sort: "price".into(), ..Default::default() }).0, vec![2, 9]);
        assert_eq!(q(&st, ListingFilter { exchange_only: true, ..Default::default() }).0, vec![2]);
        assert_eq!(q(&st, ListingFilter { min_price: Some(200.0), max_price: Some(600.0), ..Default::default() }).0, vec![1]);
        assert_eq!(q(&st, ListingFilter { search_id: Some(2), ..Default::default() }).0, vec![9]);
        // the shared ad is visible under both of the searches that found it
        assert!(q(&st, ListingFilter { search_id: Some(1), ..Default::default() }).0.contains(&3));
        assert_eq!(q(&st, ListingFilter { search_id: Some(3), ..Default::default() }).0, vec![3]);
    }

    #[test]
    fn cyrillic_text_search_is_case_insensitive() {
        let st = fixture();
        assert_eq!(q(&st, ListingFilter { text: "ВЕЛОСИПЕД".into(), ..Default::default() }).0, vec![1]);
        assert_eq!(q(&st, ListingFilter { text: "алматы".into(), ..Default::default() }).0, vec![9]);
        assert_eq!(q(&st, ListingFilter { text: "ROWER".into(), ..Default::default() }).1.total, 2);
        // diacritics: Polish city typed without them, and the other way round
        assert_eq!(q(&st, ListingFilter { text: "lodz".into(), ..Default::default() }).1.total, 1, "«lodz» finds «Łódź»");
        assert_eq!(q(&st, ListingFilter { text: "Łódź".into(), ..Default::default() }).1.total, 1);
        assert_eq!(q(&st, ListingFilter { text: "dzieciecy".into(), ..Default::default() }).1.total, 1, "«dzieciecy» finds «dziecięcy»");
    }

    #[test]
    fn sorting_columns_with_nulls_last() {
        let st = fixture();
        assert_eq!(q(&st, ListingFilter { sort: "ai".into(), desc: true, ..Default::default() }).0[..3].to_vec(), vec![2, 9, 1]);
        // unanalysed ad (3) stays last in both directions
        assert_eq!(*q(&st, ListingFilter { sort: "ai".into(), desc: false, ..Default::default() }).0.last().unwrap(), 3);
        assert_eq!(q(&st, ListingFilter { sort: "price".into(), desc: false, ..Default::default() }).0, vec![3, 1, 2, 9]);
        // unknown sort keys never reach SQL
        assert!(st.query_listings(&ListingFilter { sort: "1; DROP TABLE listings".into(), ..Default::default() }).is_ok());
    }

    #[test]
    fn cells_text_and_tooltips() {
        let st = fixture();
        let (rows, _) = st.query_listings(&ListingFilter::default()).unwrap();
        let r2 = rows.iter().find(|r| r.listing_id == 2).unwrap();
        assert_eq!(cell(r2, "price").display, "900 PLN");
        assert_eq!(cell(r2, "state").display, "Новый");
        assert_eq!(cell(r2, "exchange").display, "Да");
        let ai = cell(r2, "ai");
        assert_eq!((ai.display.as_str(), ai.tone.as_str()), ("92", "good"));
        assert!(ai.tooltip.contains("Цена ниже рынка") && ai.tooltip.contains("Нет гарантии") && ai.tooltip.contains("80%"));
        assert_eq!(cell(r2, "verdict").display, "Очень выгодное");
        assert_eq!(cell(r2, "description").display, "Opis tekst");
        let r3 = rows.iter().find(|r| r.listing_id == 3).unwrap();
        assert_eq!(cell(r3, "ai").display, "—");
        assert_eq!(cell(r3, "exchange").display, "Неизвестно");
        assert_eq!(cell(r3, "verdict").display, "—", "no analysis → nothing invented");
        assert_eq!(cell(r3, "date").display, "02.12.2026 10:00");
        assert_eq!(cell(rows.iter().find(|r| r.listing_id == 1).unwrap(), "hidden_costs").tone, "bad");
    }

    #[test]
    fn price_history_column_and_details() {
        let st = fixture();
        {
            let c = st.c();
            c.execute("INSERT INTO price_history VALUES(1,1,600.0,'2026-12-01T10:00:00Z')", []).unwrap();
            c.execute("INSERT INTO price_history VALUES(1,1,500.0,'2026-12-02T10:00:00Z')", []).unwrap();
        }
        let (rows, _) = st.query_listings(&ListingFilter::default()).unwrap();
        let r = rows.iter().find(|r| r.listing_id == 1).unwrap();
        let h = cell(r, "price_history");
        assert!(h.display.starts_with("600 → 500") && h.display.ends_with("(-17%)"), "{}", h.display);
        assert_eq!(h.tone, "good");
        let d = st.listing_details("olx.pl", 1).unwrap().unwrap();
        assert_eq!(d.history.len(), 2);
        assert_eq!(d.description_text, "Opis\ntekst");
        assert!(st.listing_details("olx.pl", 999).unwrap().is_none());
    }

    #[test]
    fn settings_roundtrip_and_html_stripping() {
        let st = Store::memory().unwrap();
        assert_eq!(st.get_setting("k").unwrap(), None);
        st.set_setting("k", "1").unwrap();
        st.set_setting("k", "2").unwrap();
        assert_eq!(st.get_setting("k").unwrap().as_deref(), Some("2"));
        assert_eq!(strip_html("a&nbsp;b <br />x &amp; y<p>z</p>"), "a b\nx & y\nz");
        assert_eq!(group_thousands(1234567), "1\u{a0}234\u{a0}567");
    }

    #[test]
    fn formatting_helpers_edge_cases() {
        assert_eq!(fmt_price(None, None), "—");
        assert_eq!(fmt_price(Some(1234.5), Some("PLN")), "1234.50 PLN");
        assert_eq!(fmt_price(Some(0.0), Some("EUR")), "0 EUR");
        assert_eq!(state_label(Some("damaged")), "Повреждённый");
        assert_eq!(state_label(None), "—");
        assert_eq!(fmt_date(None), "—");
        assert_eq!(fmt_date(Some("garbage")), "—");
        assert_eq!(strip_html(""), "");
    }

    /// The window re-queries after every poll: with the maximum number of rows it must stay interactive.
    #[test]
    fn large_database_stays_fast() {
        let st = Store::memory().unwrap();
        st.add_search(&Search { name: "s".into(), domain: "olx.pl".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        {
            let c = st.c();
            let tx = c.unchecked_transaction().unwrap();
            for i in 0..20_000i64 {
                tx.execute("INSERT INTO listings(search_id,listing_id,title,url,price,price_local,city,created,first_seen,notified,domain,description) VALUES(1,?1,?2,'u',?3,?3,'Kraków','2026-12-01T10:00:00+01:00','2026-12-01T10:00:00Z',1,'olx.pl','opis')", rusqlite::params![i, format!("Rower numer {i}"), (i % 5000) as f64]).unwrap();
                for k in 0..3 {
                    tx.execute("INSERT INTO price_history VALUES(1,?1,?2,?3)", rusqlite::params![i, 100.0 + k as f64, format!("2026-12-0{}T10:00:00Z", k + 1)]).unwrap();
                }
            }
            for i in (0..20_000i64).step_by(3) {
                tx.execute("INSERT INTO ai_analysis(domain,listing_id,score,verdict,analyzed_at) VALUES('olx.pl',?1,?2,'x','2026-12-05T00:00:00Z')", rusqlite::params![i, i % 100]).unwrap();
            }
            tx.commit().unwrap();
        }
        let t = std::time::Instant::now();
        let (rows, stats) = st.query_listings(&ListingFilter { sort: "price".into(), desc: true, ..Default::default() }).unwrap();
        let first = t.elapsed();
        let t = std::time::Instant::now();
        let (_, s2) = st.query_listings(&ListingFilter { text: "numer 19".into(), only_rated: true, ..Default::default() }).unwrap();
        let second = t.elapsed();
        eprintln!("20k rows: unfiltered {first:?}, text+rated filter {second:?}");
        assert_eq!((rows.len(), stats.total), (MAX_ROWS, 20_000));
        assert!(s2.total > 0);
        assert!(first < std::time::Duration::from_secs(4) && second < std::time::Duration::from_secs(4), "too slow: {first:?} / {second:?}");
    }
}
