//! "Found listings" workspace: one deduplicated row per (domain, listing id) across all searches,
//! with quick filters, sorting, statistics and the text shown in table cells.
//! AI columns are read from `ai_analysis`; nothing is shown (and nothing is invented) for ads
//! that were not analysed.
use crate::store::{Store, SILENT_IDS};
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
    /// Flats only: these room counts (empty = any).
    #[serde(default)]
    pub rooms: Vec<u8>,
    pub min_area: Option<f64>,
    pub max_area: Option<f64>,
    /// Price of one m², in the ad's own currency.
    pub min_price_m2: Option<f64>,
    pub max_price_m2: Option<f64>,
    /// `sale` / `rent_long`
    pub deal: Option<String>,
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
    /// Typed facts of a real estate ad and its price per m² against comparables; `None` for other ads.
    pub realty: Option<RealtyInfo>,
}

/// What the table shows about a flat. `assessment` is filled after the query, from everything the program has collected.
#[derive(Debug, Clone, Serialize, Default)]
pub struct RealtyInfo {
    /// `sale` / `rent_long` / `rent_daily`
    pub deal: String,
    /// `flat` / `house` / `room` / `commercial` / `land`
    pub property: String,
    pub plot: Option<f64>,
    pub rooms: Option<u8>,
    pub area_m2: Option<f64>,
    pub floor: Option<u16>,
    pub floors: Option<u16>,
    pub year_built: Option<u16>,
    pub market: Option<String>,
    pub district: Option<String>,
    pub building: Option<String>,
    pub renovation: Option<String>,
    pub housing_class: Option<String>,
    pub assessment: Option<crate::realty::Outcome>,
    /// A cheaper ad looks like the same flat published again.
    pub probable_copy: bool,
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

    /// Price of one m² (the ad's own currency); `None` unless both the price and the area are known.
    pub fn price_per_m2(&self) -> Option<f64> {
        self.realty_ad().and_then(|a| a.price_m2())
    }

    /// The ad as the comparison sees it; `None` for anything but a flat with a known deal.
    pub fn realty_ad(&self) -> Option<crate::realty::Ad> {
        let r = self.realty.as_ref()?;
        Some(crate::realty::Ad {
            key: self.key(),
            deal: crate::realty::Deal::from_key(&r.deal)?,
            property: crate::realty::Property::from_key(&r.property)?,
            plot: r.plot,
            rooms: r.rooms,
            area_m2: r.area_m2,
            price: self.price,
            currency: self.currency.clone(),
            city: self.city.clone(),
            district: r.district.clone(),
            market: r.market.clone(),
            floor: r.floor,
            floors: r.floors,
            photo: self.photo.clone(),
            title: self.title.clone(),
            published: self.created.clone(),
            year_built: r.year_built,
            building: r.building.clone(),
            renovation: r.renovation.clone(),
            housing_class: r.housing_class.clone(),
            first_price: self.first_price,
        })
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
    /// The estimate block of a flat's card.
    pub flat: Option<FlatCard>,
}

/// The slower part of a flat's card: see [`Store::flat_outlook`].
#[derive(Debug, Clone, Serialize)]
pub struct FlatOutlook {
    pub expected: Option<crate::realty::metrics::Expected>,
    /// Days since the ad was published, and the same for the ads of the city.
    pub days: Option<f64>,
    pub city_age: Option<crate::realty::metrics::Age>,
    /// An earlier, higher price.
    pub was: Option<f64>,
}

/// Comparables listed in a card.
const CARD_COMPS: usize = 8;

/// What the card of a flat shows: the price of an m², its place among comparables and the nearest of them.
#[derive(Debug, Clone, Serialize)]
pub struct FlatCard {
    pub price_m2: Option<f64>,
    /// What the price is for: `` (sale), `month`, `day`.
    pub period: &'static str,
    /// Photos can tell its condition.
    pub home: bool,
    pub estimate: Option<crate::realty::Assessment>,
    /// How the comparables were chosen, or why there is no estimate; ready text.
    pub basis: String,
    /// Facts that move a price but are not counted in the estimate; ready text.
    pub notes: Vec<String>,
    pub probable_copy: bool,
    pub comps: Vec<crate::realty::Ad>,
    /// What a local model saw on the photos, if the user asked for it.
    pub photo: Option<crate::realty::photos::Rating>,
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
        "price_m2" => "CASE WHEN f.area_m2 > 0 AND f.property <> 'commercial' THEN l.price_local / f.area_m2 END",
        "area" => "f.area_m2",
        "rooms" => "f.rooms",
        "floor" => "f.floor",
        "views" => "l.views",
        // "vs_median" needs the comparison of all ads and is sorted after the query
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
    EXISTS(SELECT 1 FROM listing_meta m WHERE m.domain IS l.domain AND m.listing_id = l.listing_id AND m.viewed_at IS NOT NULL),
    f.deal, f.rooms, f.area_m2, f.floor, f.floors, f.year_built, f.market, f.district, f.building, f.renovation, f.housing_class, f.property, f.plot
  FROM listings l
  LEFT JOIN ai_analysis a ON a.domain IS l.domain AND a.listing_id = l.listing_id
  LEFT JOIN realty_facts f ON f.domain IS l.domain AND f.listing_id = l.listing_id";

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
        realty: match r.get::<_, Option<String>>(38)? {
            Some(deal) => Some(RealtyInfo { deal, rooms: r.get(39)?, area_m2: r.get(40)?, floor: r.get(41)?, floors: r.get(42)?, year_built: r.get(43)?, market: r.get(44)?, district: r.get(45)?, building: r.get(46)?, renovation: r.get(47)?, housing_class: r.get(48)?, property: r.get(49)?, plot: r.get(50)?, assessment: None, probable_copy: false }),
            None => None,
        },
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
            // a silent search holds a whole city: its ads are shown in its own tab, among the favourites, and nowhere else
            None if !f.favorites_only => {
                w.raw(&format!("l.search_id NOT IN {SILENT_IDS}"));
                w.raw(&format!("l.rowid = (SELECT MAX(x.rowid) FROM listings x WHERE x.domain IS l.domain AND x.listing_id = l.listing_id AND x.search_id NOT IN {SILENT_IDS})"));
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
        if !f.rooms.is_empty() {
            let list = f.rooms.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
            w.raw(&format!("f.rooms IN ({list})"));
        }
        if let Some(v) = f.min_area {
            w.bind("f.area_m2 >= ?", Value::Real(v));
        }
        if let Some(v) = f.max_area {
            w.bind("f.area_m2 <= ?", Value::Real(v));
        }
        if let Some(v) = f.min_price_m2 {
            w.bind("f.area_m2 > 0 AND f.property <> 'commercial' AND l.price_local / f.area_m2 >= ?", Value::Real(v));
        }
        if let Some(v) = f.max_price_m2 {
            w.bind("f.area_m2 > 0 AND f.property <> 'commercial' AND l.price_local / f.area_m2 <= ?", Value::Real(v));
        }
        if let Some(d) = f.deal.as_deref().filter(|d| crate::realty::Deal::from_key(d).is_some()) {
            w.bind("f.deal = ?", Value::Text(d.into()));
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
        if f.sort == "vs_median" {
            self.assess_rows(&mut rows)?;
            // the ads without an estimate stay last in both directions
            let dev = |r: &Row| match r.realty.as_ref().and_then(|x| x.assessment.as_ref()) {
                Some(Ok(a)) => Some(a.deviation_pct),
                _ => None,
            };
            rows.sort_by(|a, b| match (dev(a), dev(b)) {
                (Some(x), Some(y)) => if f.desc { y.total_cmp(&x) } else { x.total_cmp(&y) },
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            });
            rows.truncate(view_cap);
        } else {
            rows.truncate(view_cap);
            self.assess_rows(&mut rows)?;
        }
        Ok((rows, stats))
    }

    /// Everything the program has collected about flats (each ad once, without the ones the user deleted).
    pub fn realty_pool(&self) -> Result<Vec<crate::realty::Ad>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT f.domain, f.listing_id, f.deal, f.rooms, f.area_m2, f.floor, f.floors, f.market, f.district, l.price, l.currency, l.city, l.photo, l.title, l.created,
                    f.year_built, f.building, f.renovation, f.housing_class,
                    (SELECT ph.price FROM price_history ph WHERE ph.search_id=l.search_id AND ph.listing_id=l.listing_id AND ph.price IS NOT NULL ORDER BY ph.at, ph.rowid LIMIT 1), f.previous_price, f.property, f.plot
               FROM realty_facts f
               JOIN listings l ON l.domain IS f.domain AND l.listing_id = f.listing_id
              WHERE l.rowid = (SELECT MAX(x.rowid) FROM listings x WHERE x.domain IS f.domain AND x.listing_id = f.listing_id)
                AND NOT EXISTS(SELECT 1 FROM listing_meta m WHERE m.domain IS f.domain AND m.listing_id = f.listing_id AND m.excluded = 1)",
        )?;
        let rows = st.query_map([], |r| {
            let (deal, property): (String, String) = (r.get(2)?, r.get(21)?);
            let ad = crate::realty::Ad {
                key: format!("{}:{}", r.get::<_, String>(0)?, r.get::<_, i64>(1)?),
                plot: r.get(22)?,
                rooms: r.get(3)?,
                area_m2: r.get(4)?,
                floor: r.get(5)?,
                floors: r.get(6)?,
                market: r.get(7)?,
                district: r.get(8)?,
                price: r.get(9)?,
                currency: r.get(10)?,
                city: r.get(11)?,
                photo: r.get(12)?,
                title: r.get(13)?,
                published: r.get(14)?,
                year_built: r.get(15)?,
                building: r.get(16)?,
                renovation: r.get(17)?,
                housing_class: r.get(18)?,
                // the site's own "was" price, else the first one the program saw
                first_price: r.get::<_, Option<f64>>(20)?.or(r.get(19)?),
                ..Default::default()
            };
            // a deal this release does not know (written by a newer one) is left out, not guessed
            Ok(crate::realty::Deal::from_key(&deal).zip(crate::realty::Property::from_key(&property)).map(|(deal, property)| crate::realty::Ad { deal, property, ..ad }))
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?.into_iter().flatten().collect())
    }

    /// The row with its comparison, and the estimate block of the card if it is a flat.
    fn flat_card(&self, mut row: Row) -> Result<(Row, Option<FlatCard>)> {
        let Some(ad) = row.realty_ad() else { return Ok((row, None)) };
        let pool = crate::realty::Pool::new(self.realty_pool()?);
        let outcome = pool.assess(&ad);
        let copy = pool.is_copy(&ad.key);
        let (estimate, basis, comps) = match &outcome {
            Ok(a) => (Some(a.clone()), step_text(a.step, ad.property), pool.comparables(&ad, a.step, CARD_COMPS)),
            Err(g) => (None, crate::i18n::trf("Оценки нет: {0}", &[&gap_text(*g)]), vec![]),
        };
        let mut notes = vec![];
        if ad.property != crate::realty::Property::Flat {
            if let Some(p) = ad.plot {
                notes.push(crate::i18n::trf("участок, соток: {0}", &[&plain_number(p)]));
            }
        } else if ad.floor == Some(1) {
            notes.push(crate::i18n::tr("первый этаж"));
        } else if ad.floor.is_some() && ad.floor == ad.floors {
            notes.push(crate::i18n::tr("последний этаж"));
        }
        if let Some(y) = row.realty.as_ref().and_then(|x| x.year_built) {
            notes.push(crate::i18n::trf("год постройки: {0}", &[&y]));
        }
        let card = FlatCard { price_m2: ad.price_m2(), period: match ad.deal {
            crate::realty::Deal::Sale => "",
            crate::realty::Deal::RentLong => "month",
            crate::realty::Deal::RentDaily => "day",
        }, home: ad.property.is_home(), estimate, basis, notes, probable_copy: copy, comps, photo: self.photo_rating(&row.domain, row.listing_id)?.map(crate::realty::photos::Rating::named) };
        if let Some(x) = row.realty.as_mut() {
            x.assessment = Some(outcome);
            x.probable_copy = copy;
        }
        Ok((row, Some(card)))
    }

    /// What similar flats are offered for, learned from all ads of the flat's city and deal, and how long they stay.
    /// Reads and checks every one of them: for one opened card.
    pub fn flat_outlook(&self, row: &Row) -> Result<Option<FlatOutlook>> {
        use crate::realty::metrics;
        let Some(ad) = row.realty_ad() else { return Ok(None) };
        let all = self.realty_pool()?;
        let city = |a: &crate::realty::Ad| crate::text::fold(a.city.as_deref().unwrap_or("").trim());
        let mine: Vec<crate::realty::Ad> = all.into_iter().filter(|a| a.deal == ad.deal && a.property == ad.property && city(a) == city(&ad)).collect();
        let pool = crate::realty::Pool::new(mine.clone());
        let usable: Vec<&crate::realty::Ad> = mine.iter().filter(|a| a.special().is_none() && !pool.is_copy(&a.key)).collect();
        let learned = metrics::learn(&metrics::check(&pool, &usable), usable.len());
        let mut expected = learned.as_ref().zip(pool.assess(&ad).ok()).and_then(|(l, e)| metrics::expected(l, &ad, &e));
        if let Some(x) = expected.as_mut() {
            x.corrections.iter_mut().for_each(|c| c.1 = crate::realty::labels::level(&c.1));
        }
        let now = chrono::Utc::now();
        Ok(Some(FlatOutlook { expected, days: metrics::days_since(ad.published.as_deref(), now), city_age: metrics::age(&usable, now), was: ad.first_price.filter(|p| ad.price.is_some_and(|now| *p > now * 1.001)) }))
    }

    /// Fills the comparison of every flat among `rows`; costs nothing when there are none.
    fn assess_rows(&self, rows: &mut [Row]) -> Result<()> {
        if !rows.iter().any(|r| r.realty.is_some()) {
            return Ok(());
        }
        let pool = crate::realty::Pool::new(self.realty_pool()?);
        let ads: Vec<(usize, crate::realty::Ad)> = rows.iter().enumerate().filter_map(|(i, r)| Some((i, r.realty_ad()?))).collect();
        let outcomes = pool.assess_all(&ads.iter().map(|a| &a.1).collect::<Vec<_>>());
        for ((i, ad), o) in ads.iter().zip(outcomes) {
            if let Some(x) = rows[*i].realty.as_mut() {
                x.assessment = Some(o);
                x.probable_copy = pool.is_copy(&ad.key);
            }
        }
        Ok(())
    }

    /// Latest row of one listing (any search that found it; a silent one only when no other did). Flats are not compared here.
    pub fn listing_row(&self, domain: &str, listing_id: i64) -> Result<Option<Row>> {
        use rusqlite::OptionalExtension;
        let row = {
            let c = self.c();
            c.query_row(&format!("{SELECT} WHERE l.domain IS ?1 AND l.listing_id = ?2 ORDER BY l.search_id IN {SILENT_IDS}, l.rowid DESC LIMIT 1"), rusqlite::params![domain, listing_id], map_row).optional()?
        };
        Ok(row)
    }

    /// [`listing_row`](Self::listing_row) with the comparison of its flat. That reads every collected flat: for one card or message, not for lists.
    pub fn assessed_row(&self, domain: &str, listing_id: i64) -> Result<Option<Row>> {
        let row = self.listing_row(domain, listing_id)?;
        self.assessed(row)
    }

    /// A row with the comparison of its flat filled in (other rows are returned as they are).
    pub(crate) fn assessed(&self, row: Option<Row>) -> Result<Option<Row>> {
        let Some(mut r) = row else { return Ok(None) };
        self.assess_rows(std::slice::from_mut(&mut r))?;
        Ok(Some(r))
    }

    /// The newest listings of all searches, each once and without those the user deleted.
    pub fn newest_listings(&self, limit: usize) -> Result<Vec<Row>> {
        let c = self.c();
        let mut st = c.prepare(&format!(
            "{SELECT} WHERE l.rowid IN (SELECT MAX(x.rowid) FROM listings x WHERE x.search_id NOT IN {SILENT_IDS} GROUP BY x.domain, x.listing_id ORDER BY 1 DESC LIMIT ?1)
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
        let row = {
            let c = self.c();
            c.query_row(&format!("{SELECT} WHERE l.domain IS ?1 AND l.listing_id = ?2 AND l.search_id IN ({ids}) ORDER BY l.rowid DESC LIMIT 1"), rusqlite::params![domain, listing_id], map_row).optional()?
        };
        self.assessed(row)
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
        let (row, flat) = self.flat_card(row)?;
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
        Ok(Some(Details { row, photos, history, description_text, ai_history, flat }))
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
    ("price_m2", "Цена за м²"),
    ("vs_median", "К медиане"),
    ("rooms", "Комнаты"),
    ("area", "Площадь"),
    ("floor", "Этаж"),
    ("views", "Просмотры"),
];

/// Columns that are off until the user turns them on: they say nothing about most ads.
pub const OPTIONAL_COLUMNS: &[&str] = &["price_m2", "vs_median", "rooms", "area", "floor", "views"];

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

/// One line for a message: the price of one m² and, when there is an estimate, its place among comparables.
pub fn realty_line(r: &Row) -> Option<String> {
    let m2 = r.price_per_m2()?;
    let mut s = format!("{}/{}", fmt_price(Some(m2.round()), r.currency.as_deref()), crate::i18n::tr("м²"));
    if let Some(Ok(a)) = r.realty.as_ref().and_then(|x| x.assessment.as_ref()) {
        s += &format!(" · {}{:+.0} % {} ({})", if a.approximate { "≈ " } else { "" }, a.deviation_pct, crate::i18n::tr("к медиане"), crate::i18n::trf("аналогов: {0}", &[&a.n]));
    }
    Some(s)
}

/// `57` or `57.5` (an area written without a pointless `.0`).
fn plain_number(x: f64) -> String {
    if x.fract() == 0.0 { format!("{x:.0}") } else { format!("{x:.1}") }
}

fn gap_text(g: crate::realty::Gap) -> String {
    use crate::realty::Gap;
    match g {
        Gap::NoPrice => crate::i18n::tr("у объявления нет цены"),
        Gap::NoArea => crate::i18n::tr("у объявления не указана площадь"),
        Gap::NoRooms => crate::i18n::tr("у объявления не указано число комнат"),
        Gap::NoCity => crate::i18n::tr("у объявления не указан город"),
        Gap::Special(s) => crate::i18n::tr(match s {
            crate::realty::assess::Special::Share => "это комната или подселение, с целыми квартирами не сравнивается",
            crate::realty::assess::Special::Daily => "это посуточная аренда, с долгой не сравнивается",
            crate::realty::assess::Special::Hourly => "это почасовая аренда, ни с суточной, ни с долгой не сравнивается",
            crate::realty::assess::Special::Basement => "это цокольный или подвальный этаж, с обычными квартирами не сравнивается",
        }),
        Gap::Varied => crate::i18n::tr("цены помещений указаны по-разному (за м² и за всё), сравнивать их нельзя"),
        Gap::TooFew(n) => crate::i18n::trf("аналогов слишком мало: {0}, нужно не меньше {1}", &[&n, &crate::realty::assess::MIN_COMPS]),
    }
}

fn step_text(s: crate::realty::Step, p: crate::realty::Property) -> String {
    use crate::realty::Step;
    if p != crate::realty::Property::Flat {
        return crate::i18n::tr(match s {
            Step::District => "Подбор: тот же район и вид недвижимости, площадь ±20 %",
            Step::City => "Подбор: весь город, тот же вид недвижимости, площадь ±20 %",
            Step::CityWide => "Подбор: весь город, тот же вид недвижимости, площадь ±30 %",
        });
    }
    crate::i18n::tr(match s {
        Step::District => "Подбор: тот же район, то же число комнат, площадь ±20 %",
        Step::City => "Подбор: весь город, то же число комнат, площадь ±20 %",
        Step::CityWide => "Подбор: весь город, то же число комнат, площадь ±30 %",
    })
}

/// The columns of a flat: facts, price per m² and the place among comparables. Other ads show a dash.
fn realty_cell(r: &Row, col: &str, c: &mut CellData) {
    c.display = "—".into();
    if col == "views" {
        if let Some(v) = r.views {
            c.display = group_thousands(v);
            c.tooltip = crate::i18n::tr("Просмотры — это не продажи и не спрос");
        }
        return;
    }
    let Some(x) = r.realty.as_ref() else { return };
    match col {
        "rooms" => {
            if let Some(n) = x.rooms {
                c.display = n.to_string();
            }
        }
        "area" => {
            if let Some(a) = x.area_m2 {
                c.display = format!("{} {}", plain_number(a), crate::i18n::tr("м²"));
            }
        }
        "floor" => match (x.floor, x.floors) {
            (Some(f), Some(n)) => c.display = format!("{f}/{n}"),
            (Some(f), None) => c.display = f.to_string(),
            _ => {}
        },
        "price_m2" => {
            if let Some(m2) = r.price_per_m2() {
                c.display = format!("{}/{}", fmt_price(Some(m2.round()), r.currency.as_deref()), crate::i18n::tr("м²"));
                match x.deal.as_str() {
                    "rent_long" => c.tooltip = crate::i18n::tr("Аренда: цена за месяц"),
                    "rent_daily" => c.tooltip = crate::i18n::tr("Аренда: цена за сутки"),
                    _ => {}
                }
            }
        }
        _ => match &x.assessment {
            Some(Ok(a)) => {
                c.display = format!("{}{:+.0} %", if a.approximate { "≈ " } else { "" }, a.deviation_pct);
                c.tone = match a.position {
                    crate::realty::Position::BelowTypical => "info",
                    crate::realty::Position::AboveTypical => "warn",
                    crate::realty::Position::Typical => "",
                }
                .into();
                let money = |v: f64| fmt_price(Some(v.round()), r.currency.as_deref());
                let mut t = vec![
                    crate::i18n::trf("Медиана цены за м² у аналогов: {0}", &[&money(a.median)]),
                    crate::i18n::trf("Типичный диапазон (четверти): {0} — {1}", &[&money(a.q1), &money(a.q3)]),
                    crate::i18n::trf("Аналогов: {0}; отложено как выбросы: {1}", &[&a.n, &a.outliers]),
                    step_text(a.step, crate::realty::Property::from_key(&x.property).unwrap_or_default()),
                ];
                if a.approximate {
                    t.push(crate::i18n::trf("Приблизительно: аналогов меньше {0}", &[&crate::realty::assess::ENOUGH_COMPS]));
                }
                if x.probable_copy {
                    t.push(crate::i18n::tr("Похоже на копию более дешёвого объявления: в аналоги не входит"));
                }
                t.push(crate::i18n::tr("Это цены объявлений, а не сделок; учтены только объявления, собранные программой"));
                c.tooltip = t.join("\n");
            }
            Some(Err(g)) => {
                c.tooltip = crate::i18n::trf("Оценки нет: {0}", &[&gap_text(*g)]);
                if x.probable_copy {
                    c.tooltip += &format!("\n{}", crate::i18n::tr("Похоже на копию более дешёвого объявления: в аналоги не входит"));
                }
            }
            None => {}
        },
    }
}

pub fn cell(r: &Row, col: &str) -> CellData {
    let mut c = CellData { key: r.key(), ..Default::default() };
    match col {
        "title" => {
            let copy = r.realty.as_ref().is_some_and(|x| x.probable_copy);
            c.display = format!("{}{}{}", if r.favorite { "⭐ " } else { "" }, if copy { "⧉ " } else { "" }, r.title);
            c.tooltip = if copy { format!("{}\n{}", r.title, crate::i18n::tr("Похоже на копию более дешёвого объявления: в аналоги не входит")) } else { r.title.clone() };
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
        "price_m2" | "vs_median" | "rooms" | "area" | "floor" | "views" => realty_cell(r, col, &mut c),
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

    fn flat_ad(id: i64, per_m2: f64, area: Option<f64>) -> crate::olx::Listing {
        let facts = crate::realty::Facts { deal: Some(crate::realty::Deal::Sale), property: Some(crate::realty::Property::Flat), rooms: Some(2), area_m2: area, floor: Some(3), floors: Some(9), district: Some("Бостандыкский".into()), ..Default::default() };
        crate::olx::Listing {
            id,
            title: format!("Квартира {id}"),
            url: "u".into(),
            price: Some(per_m2 * area.unwrap_or(50.0)),
            currency: Some("KZT".into()),
            price_local: Some(per_m2 * area.unwrap_or(50.0)),
            city: Some("Алматы".into()),
            photo: Some(format!("https://x/{id}.jpg")),
            created: Some("2030-01-01T00:00:00+00:00".into()),
            realty: Some(facts),
            ..Default::default()
        }
    }

    #[test]
    fn flats_are_compared_sorted_and_shown_in_the_table_and_export() {
        let st = Store::memory().unwrap();
        let id = st.add_search(&Search { name: "s".into(), domain: "olx.kz".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        let mut items: Vec<_> = (1..=20).map(|i| flat_ad(i, 800_000.0 + 1_000.0 * i as f64, Some(50.0))).collect();
        items.push(flat_ad(100, 1_200_000.0, Some(50.0))); // dear
        items.push(flat_ad(101, 900_000.0, None)); // no area
        items.push(crate::olx::Listing { id: 102, title: "Велосипед".into(), url: "u".into(), price: Some(5.0), created: Some("2030-01-01T00:00:00+00:00".into()), ..Default::default() });
        st.seed(id, &items).unwrap();
        let get = |sort: &str, desc: bool| st.query_listings(&ListingFilter { sort: sort.into(), desc, ..Default::default() }).unwrap().0;
        let ids = |rows: &[Row]| rows.iter().map(|r| r.listing_id).collect::<Vec<_>>();

        let rows = get("date", true);
        let dear = rows.iter().find(|r| r.listing_id == 100).unwrap();
        let a = dear.realty.as_ref().unwrap().assessment.clone().unwrap().expect("20 comparables are enough");
        assert_eq!((a.n, a.step, a.approximate, a.position), (20, crate::realty::Step::District, false, crate::realty::Position::AboveTypical));
        assert!(a.deviation_pct > 40.0, "{a:?}");
        assert!(matches!(rows.iter().find(|r| r.listing_id == 101).unwrap().realty.as_ref().unwrap().assessment, Some(Err(crate::realty::Gap::NoArea))));
        assert!(rows.iter().find(|r| r.listing_id == 102).unwrap().realty.is_none(), "not a flat: no facts, no estimate");

        // sorting by price per m²; flats without an area and other ads stay last in both directions
        assert_eq!(ids(&get("price_m2", true))[0], 100);
        assert_eq!(ids(&get("price_m2", false))[0], 1);
        for desc in [true, false] {
            let r = ids(&get("price_m2", desc));
            assert_eq!(&r[r.len() - 2..].iter().copied().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>(), &[101, 102], "desc={desc}");
        }
        // sorting by the place among comparables, which needs all of them: same rules
        assert_eq!(ids(&get("vs_median", true))[0], 100);
        assert_eq!(ids(&get("vs_median", false))[0], 1);
        let tail = ids(&get("vs_median", false));
        assert_eq!(tail.len(), 23);
        assert!(tail[21..].contains(&101) && tail[21..].contains(&102));
        assert_eq!(ids(&get("area", false)).len(), 23);

        // cells
        let d = cell(dear, "vs_median");
        assert!(d.display.starts_with('+') && !d.display.starts_with("≈"), "{}", d.display);
        assert_eq!(d.tone, "warn");
        assert!(d.tooltip.contains("20") && d.tooltip.contains("район"), "{}", d.tooltip);
        let no_area = rows.iter().find(|r| r.listing_id == 101).unwrap();
        assert_eq!(cell(no_area, "vs_median").display, "—");
        assert!(cell(no_area, "vs_median").tooltip.contains("площадь"), "{}", cell(no_area, "vs_median").tooltip);
        assert_eq!((cell(dear, "rooms").display.as_str(), cell(dear, "floor").display.as_str()), ("2", "3/9"));
        assert_eq!(cell(dear, "area").display, "50 м²");
        assert!(cell(dear, "price_m2").display.contains("1\u{a0}200\u{a0}000"), "{}", cell(dear, "price_m2").display);
        let bike = rows.iter().find(|r| r.listing_id == 102).unwrap();
        for col in ["price_m2", "vs_median", "rooms", "area", "floor", "views"] {
            assert_eq!(cell(bike, col).display, "—", "{col}");
        }
        // export: numbers stay numbers, nothing is invented
        use crate::export::{value, Val};
        assert_eq!(value(dear, "rooms"), Val::Num(2.0));
        assert_eq!(value(dear, "price_m2"), Val::Num(1_200_000.0));
        assert!(matches!(value(dear, "vs_median"), Val::Num(x) if x > 40.0));
        assert_eq!((value(no_area, "price_m2"), value(no_area, "vs_median"), value(bike, "area")), (Val::Empty, Val::Empty, Val::Empty));
    }

    #[test]
    fn flat_filters_copy_marks_and_the_telegram_line() {
        let st = Store::memory().unwrap();
        let id = st.add_search(&Search { name: "s".into(), domain: "olx.kz".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        let mut items: Vec<_> = (1..=20).map(|i| flat_ad(i, 800_000.0 + 1_000.0 * i as f64, Some(40.0 + i as f64))).collect();
        // a flat of 3 rooms; and a copy of ad 5 (same photo, figures within the limits, 0.4 % dearer)
        let three = crate::olx::Listing { realty: Some(crate::realty::Facts { rooms: Some(3), area_m2: Some(80.0), ..items[0].realty.clone().unwrap() }), ..flat_ad(50, 900_000.0, Some(80.0)) };
        let five = items[4].clone();
        let copy = crate::olx::Listing { id: 200, title: "Другое название".into(), price: five.price.map(|p| p * 1.004), photo: five.photo.clone(), ..five.clone() };
        items.extend([three, copy]);
        st.seed(id, &items).unwrap();
        let ids = |f: ListingFilter| {
            let mut v: Vec<i64> = st.query_listings(&f).unwrap().0.iter().map(|r| r.listing_id).collect();
            v.sort();
            v
        };
        assert_eq!(ids(ListingFilter { rooms: vec![3], ..Default::default() }), [50]);
        assert_eq!(ids(ListingFilter { rooms: vec![1, 3], ..Default::default() }), [50]);
        assert_eq!(ids(ListingFilter { min_area: Some(75.0), ..Default::default() }), [50]);
        assert_eq!(ids(ListingFilter { max_area: Some(42.0), ..Default::default() }), [1, 2]);
        assert_eq!(ids(ListingFilter { min_price_m2: Some(819_000.0), ..Default::default() }), [19, 20, 50]);
        assert_eq!(ids(ListingFilter { max_price_m2: Some(802_500.0), ..Default::default() }), [1, 2]);
        assert_eq!(ids(ListingFilter { deal: Some("sale".into()), ..Default::default() }).len(), 22);
        assert!(ids(ListingFilter { deal: Some("rent_long".into()), ..Default::default() }).is_empty());
        assert_eq!(ids(ListingFilter { deal: Some("nonsense".into()), ..Default::default() }).len(), 22, "an unknown deal is ignored, not a reason to hide everything");

        let rows = st.query_listings(&ListingFilter::default()).unwrap().0;
        let find = |id: i64| rows.iter().find(|r| r.listing_id == id).unwrap();
        assert!(find(200).realty.as_ref().unwrap().probable_copy && !find(5).realty.as_ref().unwrap().probable_copy);
        assert!(cell(find(200), "title").display.starts_with("⧉ ") && !cell(find(5), "title").display.contains('⧉'));
        assert!(cell(find(200), "title").tooltip.contains("копию"), "{}", cell(find(200), "title").tooltip);

        // the line of a message: price of an m², deviation, number of comparables
        assert!(st.listing_row("olx.kz", 5).unwrap().unwrap().realty.unwrap().assessment.is_none(), "a plain row does not read all the flats");
        let row = st.assessed_row("olx.kz", 5).unwrap().unwrap();
        let line = realty_line(&row).expect("a flat with an estimate");
        assert!(line.contains("/м²") && line.contains("к медиане") && line.contains("аналогов: "), "{line}");
        let html = crate::notify::Note::from_row(&row, &[]).html(&crate::notify::NotifySettings::default(), &[], false, 3500);
        assert!(html.contains("📐") && html.contains("к медиане"), "{html}");
        // not a flat: no line at all
        st.seed(id, &[crate::olx::Listing { id: 300, title: "Стол".into(), url: "u".into(), price: Some(5.0), ..Default::default() }]).unwrap();
        let table = st.listing_row("olx.kz", 300).unwrap().unwrap();
        assert!(realty_line(&table).is_none() && !crate::notify::Note::from_row(&table, &[]).html(&crate::notify::NotifySettings::default(), &[], false, 3500).contains("📐"));
    }

    #[test]
    fn the_card_of_a_flat_explains_the_estimate_and_lists_the_nearest_comparables() {
        let st = Store::memory().unwrap();
        let id = st.add_search(&Search { name: "s".into(), domain: "olx.kz".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        let mut items: Vec<_> = (1..=20).map(|i| flat_ad(i, 800_000.0 + 1_000.0 * i as f64, Some(44.0 + i as f64 * 0.6))).collect();
        items.push(flat_ad(60, 5_000_000.0, Some(50.0))); // an outlier next to it in area must not be listed
        let ground = |l: crate::olx::Listing| crate::olx::Listing { realty: l.realty.map(|f| crate::realty::Facts { floor: Some(1), year_built: Some(1975), ..f }), ..l };
        items.push(ground(flat_ad(100, 900_000.0, Some(50.0))));
        items.push(flat_ad(101, 900_000.0, None));
        items.push(crate::olx::Listing { id: 102, title: "Стол".into(), url: "u".into(), price: Some(5.0), ..Default::default() });
        st.seed(id, &items).unwrap();
        let f = st.listing_details("olx.kz", 100).unwrap().unwrap().flat.expect("a flat has the block");
        let e = f.estimate.as_ref().unwrap();
        assert_eq!((e.n, e.outliers, f.comps.len(), f.price_m2), (20, 1, CARD_COMPS, Some(900_000.0)));
        assert_eq!(f.comps[0].key, "olx.kz:10", "50 m² is the nearest");
        let far: Vec<f64> = f.comps.iter().map(|c| (c.area_m2.unwrap() - 50.0).abs()).collect();
        assert!(far.windows(2).all(|w| w[0] <= w[1]) && f.comps.iter().all(|c| c.key != "olx.kz:60" && c.key != "olx.kz:100"), "{far:?}");
        assert_eq!(f.notes, ["первый этаж", "год постройки: 1975"]);
        assert!(f.basis.contains("тот же район"));
        // no area: the reason instead of numbers; not a flat: no block
        let none = st.listing_details("olx.kz", 101).unwrap().unwrap().flat.unwrap();
        assert!(none.estimate.is_none() && none.comps.is_empty() && none.basis.contains("площадь"), "{}", none.basis);
        assert!(st.listing_details("olx.kz", 102).unwrap().unwrap().flat.is_none());
    }

    #[test]
    fn ads_of_a_silent_search_stay_out_of_the_common_lists() {
        let st = Store::memory().unwrap();
        let add = |name: &str| st.add_search(&Search { name: name.into(), domain: "olx.kz".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        let (mine, city) = (add("mine"), add("city"));
        st.set_search_silent(city).unwrap();
        st.seed(mine, &[flat_ad(1, 800_000.0, Some(50.0))]).unwrap();
        st.seed(city, &(1..=9).map(|i| flat_ad(i, 800_000.0 + i as f64, Some(50.0))).collect::<Vec<_>>()).unwrap();
        let ids = |f: ListingFilter| {
            let mut v: Vec<i64> = st.query_listings(&f).unwrap().0.iter().map(|r| r.listing_id).collect();
            v.sort();
            v
        };
        assert_eq!(ids(ListingFilter::default()), [1], "found by the user's own search too");
        assert_eq!(ids(ListingFilter { search_id: Some(city), ..Default::default() }).len(), 9, "its own tab shows everything");
        st.fav_set("olx.kz", 7, true).unwrap();
        assert_eq!(ids(ListingFilter { favorites_only: true, ..Default::default() }), [7]);
        assert_eq!(st.newest_listings(50).unwrap().len(), 1);
        assert_eq!(st.realty_pool().unwrap().len(), 9, "the statistics use all of them");
        // the later row of the silent search must not take the ad away from the search that has a chat
        assert_eq!(st.listing_row("olx.kz", 1).unwrap().unwrap().search_id, mine);
        assert_eq!(st.listing_row("olx.kz", 7).unwrap().unwrap().search_id, city);
    }

    #[test]
    fn a_deleted_flat_is_not_a_comparable_and_other_cities_do_not_mix() {
        let st = Store::memory().unwrap();
        let id = st.add_search(&Search { name: "s".into(), domain: "olx.kz".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        let mut items: Vec<_> = (1..=6).map(|i| flat_ad(i, 800_000.0 + 1_000.0 * i as f64, Some(50.0))).collect();
        items.extend((10..=30).map(|i| crate::olx::Listing { city: Some("Астана".into()), ..flat_ad(i, 300_000.0, Some(50.0)) }));
        items.push(flat_ad(100, 810_000.0, Some(50.0)));
        st.seed(id, &items).unwrap();
        let est = |st: &Store| st.listing_row("olx.kz", 100).unwrap().map(|r| r.key()).and_then(|_| {
            st.query_listings(&ListingFilter::default()).unwrap().0.into_iter().find(|r| r.listing_id == 100).unwrap().realty.unwrap().assessment
        });
        let a = est(&st).unwrap().expect("6 flats of the same city: approximate");
        assert_eq!((a.n, a.approximate), (6, true), "21 cheaper flats of another city are not counted");
        // deleting one comparable leaves 5, deleting another leaves 4: no estimate any more
        st.set_excluded("olx.kz", 1, true).unwrap();
        assert_eq!(est(&st).unwrap().unwrap().n, 5);
        st.set_excluded("olx.kz", 2, true).unwrap();
        assert_eq!(est(&st).unwrap(), Err(crate::realty::Gap::TooFew(4)));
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

    /// A city read by a reference search: the table, a card and the overview must stay interactive.
    #[test]
    fn twenty_thousand_flats_stay_fast() {
        let st = Store::memory().unwrap();
        let id = st.add_search(&Search { name: "s".into(), domain: "olx.kz".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        let items: Vec<_> = (0..20_000i64)
            .map(|i| {
                let l = flat_ad(i, 700_000.0 + (i % 997) as f64 * 500.0, Some(30.0 + (i % 60) as f64));
                let f = crate::realty::Facts { rooms: Some(1 + (i % 4) as u8), floor: Some(1 + (i % 9) as u16), district: Some(format!("район {}", i % 8)), ..l.realty.clone().unwrap() };
                crate::olx::Listing { realty: Some(f), ..l }
            })
            .collect();
        st.seed(id, &items).unwrap();
        let time = |what: &str, f: &dyn Fn()| {
            let t = std::time::Instant::now();
            f();
            eprintln!("20k flats, {what}: {:?}", t.elapsed());
            t.elapsed()
        };
        let table = time("table", &|| assert_eq!(st.query_listings(&ListingFilter::default()).unwrap().0.len(), MAX_ROWS));
        let sorted = time("sorted by median", &|| assert_eq!(st.query_listings(&ListingFilter { sort: "vs_median".into(), ..Default::default() }).unwrap().0.len(), MAX_ROWS));
        let card = time("card", &|| assert!(st.listing_details("olx.kz", 77).unwrap().unwrap().flat.unwrap().estimate.is_some()));
        let view = time("overview", &|| assert!(crate::realty::overview::overview(&st.realty_pool().unwrap(), &Default::default()).stats.is_some()));
        let limit = std::time::Duration::from_secs(30); // a debug build; guards against a quadratic step, not a benchmark
        assert!(table < limit && sorted < limit && card < limit && view < limit);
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
