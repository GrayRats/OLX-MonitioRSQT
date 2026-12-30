//! SQLite store: bots, chat targets, searches, listings (dedup per search), price history.
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

use crate::filters::Filters;
use crate::olx::{Category, City, Listing};

/// Ordered, append-only list. Never edit an applied migration: add a new file.
const MIGRATIONS: &[(&str, &str)] = &[
    ("001_init", include_str!("../migrations/001_init.sql")),
    ("002_multidomain", include_str!("../migrations/002_multidomain.sql")),
    ("003_city_municipality", include_str!("../migrations/003_city_municipality.sql")),
    ("004_listings_view", include_str!("../migrations/004_listings_view.sql")),
    ("005_ai_queue", include_str!("../migrations/005_ai_queue.sql")),
    ("006_favorites_notify", include_str!("../migrations/006_favorites_notify.sql")),
    ("007_listing_meta", include_str!("../migrations/007_listing_meta.sql")),
    ("008_diag_ai", include_str!("../migrations/008_diag_ai.sql")),
    ("009_filter_defs", include_str!("../migrations/009_filter_defs.sql")),
    ("010_listing_attrs", include_str!("../migrations/010_listing_attrs.sql")),
    ("011_history_paging", include_str!("../migrations/011_history_paging.sql")),
    ("012_loading", include_str!("../migrations/012_loading.sql")),
    ("013_realty", include_str!("../migrations/013_realty.sql")),
    ("014_silent_searches", include_str!("../migrations/014_silent_searches.sql")),
    ("015_photo_ratings", include_str!("../migrations/015_photo_ratings.sql")),
];

#[derive(Debug, Clone, Serialize)]
pub struct Bot {
    pub id: i64,
    pub name: String,
    pub username: Option<String>,
    pub enabled: bool,
}
#[derive(Debug, Clone, Serialize)]
pub struct Target {
    pub id: i64,
    pub bot_id: i64,
    pub chat_id: i64,
    pub title: String,
    pub approved: bool,
}
#[derive(Debug, Clone, Serialize, Default)]
pub struct Search {
    pub id: i64,
    pub name: String,
    pub domain: String,
    pub query: String,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
    pub city_id: Option<i64>,
    pub city_name: Option<String>,
    pub distance: Option<i64>,
    pub category_id: Option<i64>,
    pub sort: String,
    pub exclude: String,
    pub interval_s: i64,
    pub notify_drops: bool,
    pub active: bool,
    pub target_id: Option<i64>,
    pub seeded_at: Option<String>,
    pub last_run: Option<String>,
    pub last_error: Option<String>,
    pub filters: Filters,
    pub total_listings: i64,
    /// Older results may still be loaded on request.
    pub has_more: bool,
    /// How many listings the background loading should reach (0 = nothing asked).
    pub load_target: i64,
    /// Last check without an error.
    pub last_ok: Option<String>,
    /// Marked as collecting for the statistics only; see [`Search::is_silent`].
    pub silent: bool,
}

impl Search {
    /// Collects ads for the statistics: no messages, no AI, not in the common lists. Choosing a chat ends that.
    pub fn is_silent(&self) -> bool {
        self.silent && self.target_id.is_none()
    }
}

/// Ids of the silent searches, as a subquery (see [`Search::is_silent`]).
pub(crate) const SILENT_IDS: &str = "(SELECT id FROM searches WHERE silent=1 AND target_id IS NULL)";

/// `(listing_id, title, price, currency, url)`
pub type RecentListing = (i64, String, Option<f64>, Option<String>, String);
/// A new-listing / price-drop event awaiting delivery.
#[derive(Debug, Clone)]
pub struct Pending {
    pub listing: Listing,
    pub old_price: Option<f64>, // Some => price drop
    /// Known listing that came back to the first page after being absent for [`REAPPEAR_AFTER_HOURS`].
    pub reappeared: bool,
}

/// A listing not seen on the first results page for this long and then seen again counts as "re-appeared".
pub const REAPPEAR_AFTER_HOURS: i64 = 48;

pub struct Store {
    conn: Mutex<Connection>,
}

/// Schema version stored in `PRAGMA user_version` (= number of applied migrations).
pub fn schema_version(conn: &Connection) -> Result<usize> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize)
}

/// Apply pending migrations, each in its own transaction. Before upgrading an existing
/// database a consistent backup `<db>.bak-v<N>` (0600) is written, so user data is never at risk.
pub fn migrate(conn: &mut Connection, db_path: Option<&Path>) -> Result<()> {
    let current = schema_version(conn)?;
    if current > MIGRATIONS.len() {
        anyhow::bail!("{}", crate::i18n::trf("схема базы данных v{0} новее, чем поддерживает это приложение (v{1}): обновите приложение", &[&current, &MIGRATIONS.len()]));
    }
    if current == MIGRATIONS.len() {
        return Ok(());
    }
    let has_data: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table')", [], |r| r.get(0))?;
    if let (Some(p), true) = (db_path, has_data) {
        let bak = format!("{}.bak-v{current}", p.display());
        if !Path::new(&bak).exists() {
            conn.execute("VACUUM INTO ?1", [&bak])?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o600))?;
            }
        }
    }
    for (i, (name, sql)) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql).map_err(|e| anyhow::anyhow!("{}", crate::i18n::trf("миграция {0}: {1}", &[&name, &e])))?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
        tracing::info!("applied migration {name}");
    }
    Ok(())
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

const SEARCH_COLS: &str = "id,name,domain,query,min_price,max_price,city_id,city_name,distance,category_id,sort,exclude,interval_s,notify_drops,active,target_id,seeded_at,last_run,last_error,filters,(SELECT COUNT(*) FROM listings l WHERE l.search_id=searches.id),
    (NOT EXISTS(SELECT 1 FROM search_loads x WHERE x.search_id=searches.id) OR EXISTS(SELECT 1 FROM search_loads x WHERE x.search_id=searches.id AND (x.status IN ('open','waiting','failed') OR (x.status='limited' AND x.split=0)))),load_target,last_ok,silent";

fn row_search(r: &rusqlite::Row) -> rusqlite::Result<Search> {
    Ok(Search {
        id: r.get(0)?,
        name: r.get(1)?,
        domain: r.get(2)?,
        query: r.get(3)?,
        min_price: r.get(4)?,
        max_price: r.get(5)?,
        city_id: r.get(6)?,
        city_name: r.get(7)?,
        distance: r.get(8)?,
        category_id: r.get(9)?,
        sort: r.get(10)?,
        exclude: r.get(11)?,
        interval_s: r.get(12)?,
        notify_drops: r.get::<_, i64>(13)? != 0,
        active: r.get::<_, i64>(14)? != 0,
        target_id: r.get(15)?,
        seeded_at: r.get(16)?,
        last_run: r.get(17)?,
        last_error: r.get(18)?,
        filters: serde_json::from_str(&r.get::<_, String>(19)?).unwrap_or_default(),
        total_listings: r.get(20)?,
        // unknown (a search from before paging was stored) counts as "maybe": the first attempt finds out
        has_more: r.get::<_, Option<String>>(16)?.is_some() && r.get(21)?,
        load_target: r.get(22)?,
        last_ok: r.get(23)?,
        silent: r.get(24)?,
    })
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            let fresh = !dir.exists();
            std::fs::create_dir_all(dir)?;
            #[cfg(unix)]
            if fresh {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            }
            #[cfg(not(unix))]
            let _ = fresh;
        }
        let existed = path.exists();
        if !existed {
            // create with 0600 before sqlite touches it (tokens are stored inside)
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
            }
        }
        // the database holds bot tokens: whatever permissions an older version or the user left, tighten them
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        migrate(&mut conn, Some(path))?;
        Self::init(conn)
    }
    pub fn memory() -> Result<Self> {
        let mut conn = Connection::open_in_memory()?;
        migrate(&mut conn, None)?;
        Self::init(conn)
    }
    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Ok(Self { conn: Mutex::new(conn) })
    }
    pub(crate) fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- bots ----
    pub fn upsert_bot(&self, id: i64, name: &str, username: Option<&str>, token: &str) -> Result<()> {
        self.c().execute(
            "INSERT INTO bots(id,name,username,token) VALUES(?1,?2,?3,?4)
             ON CONFLICT(id) DO UPDATE SET name=?2, username=?3, token=?4",
            params![id, name, username, token],
        )?;
        Ok(())
    }
    pub fn bots(&self) -> Result<Vec<Bot>> {
        let c = self.c();
        let mut s = c.prepare("SELECT id,name,username,enabled FROM bots ORDER BY id")?;
        let v = s
            .query_map([], |r| Ok(Bot { id: r.get(0)?, name: r.get(1)?, username: r.get(2)?, enabled: r.get::<_, i64>(3)? != 0 }))?
            .collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }
    pub fn bot_token(&self, id: i64) -> Result<Option<String>> {
        Ok(self.c().query_row("SELECT token FROM bots WHERE id=?1", [id], |r| r.get(0)).optional()?)
    }
    pub fn enabled_bots(&self) -> Result<Vec<(i64, String)>> {
        let c = self.c();
        let mut s = c.prepare("SELECT id,token FROM bots WHERE enabled=1")?;
        let v = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }
    pub fn set_bot_enabled(&self, id: i64, on: bool) -> Result<()> {
        self.c().execute("UPDATE bots SET enabled=?2 WHERE id=?1", params![id, on as i64])?;
        Ok(())
    }
    pub fn delete_bot(&self, id: i64) -> Result<()> {
        self.c().execute("DELETE FROM bots WHERE id=?1", [id])?;
        Ok(())
    }

    // ---- targets (chats) ----
    pub fn add_target(&self, bot_id: i64, chat_id: i64, title: &str, approved: bool) -> Result<i64> {
        let c = self.c();
        c.execute(
            "INSERT INTO targets(bot_id,chat_id,title,approved) VALUES(?1,?2,?3,?4)
             ON CONFLICT(bot_id,chat_id) DO UPDATE SET title=CASE WHEN ?3<>'' THEN ?3 ELSE title END,
               approved=MAX(approved,?4)",
            params![bot_id, chat_id, title, approved as i64],
        )?;
        Ok(c.query_row("SELECT id FROM targets WHERE bot_id=?1 AND chat_id=?2", params![bot_id, chat_id], |r| r.get(0))?)
    }
    pub fn targets(&self) -> Result<Vec<Target>> {
        let c = self.c();
        let mut s = c.prepare("SELECT id,bot_id,chat_id,title,approved FROM targets ORDER BY id")?;
        let v = s
            .query_map([], |r| {
                Ok(Target { id: r.get(0)?, bot_id: r.get(1)?, chat_id: r.get(2)?, title: r.get(3)?, approved: r.get::<_, i64>(4)? != 0 })
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }
    pub fn target(&self, bot_id: i64, chat_id: i64) -> Result<Option<Target>> {
        Ok(self.targets()?.into_iter().find(|t| t.bot_id == bot_id && t.chat_id == chat_id))
    }
    pub fn target_by_id(&self, id: i64) -> Result<Option<Target>> {
        Ok(self.targets()?.into_iter().find(|t| t.id == id))
    }
    pub fn approve_target(&self, id: i64, ok: bool) -> Result<()> {
        self.c().execute("UPDATE targets SET approved=?2 WHERE id=?1", params![id, ok as i64])?;
        Ok(())
    }
    pub fn delete_target(&self, id: i64) -> Result<()> {
        self.c().execute("DELETE FROM targets WHERE id=?1", [id])?;
        Ok(())
    }

    // ---- searches ----
    pub fn add_search(&self, s: &Search) -> Result<i64> {
        let c = self.c();
        c.execute(
            "INSERT INTO searches(name,domain,query,min_price,max_price,city_id,city_name,distance,category_id,sort,exclude,interval_s,notify_drops,active,target_id,filters)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![s.name, s.domain, s.query, s.min_price, s.max_price, s.city_id, s.city_name, s.distance, s.category_id, s.sort, s.exclude, s.interval_s.max(60), s.notify_drops as i64, s.active as i64, s.target_id, serde_json::to_string(&s.filters)?],
        )?;
        Ok(c.last_insert_rowid())
    }
    /// Changing what is fetched (query/filters) resets seeding so stale results never spam the chat;
    /// cosmetic edits (name, interval, recipient) keep history.
    pub fn update_search(&self, s: &Search) -> Result<()> {
        let (mut resort, mut more_phrases) = (false, false);
        let reset = match self.search(s.id)? {
            Some(mut o) => {
                resort = o.sort != s.sort;
                let (old, new) = (crate::text::split_phrases(&o.query), crate::text::split_phrases(&s.query));
                // phrases were added and nothing else changed: what is here stays, the new requests are read silently
                if !old.is_empty() && o.query != s.query && old.iter().all(|p| new.contains(p)) {
                    more_phrases = true;
                    o.query = s.query.clone();
                }
                (o.domain.as_str(), o.query.as_str(), o.min_price, o.max_price, o.city_id, o.distance, o.category_id, o.exclude.as_str(), &o.filters)
                    != (s.domain.as_str(), s.query.as_str(), s.min_price, s.max_price, s.city_id, s.distance, s.category_id, s.exclude.as_str(), &s.filters)
            }
            None => true,
        };
        self.c().execute(
            "UPDATE searches SET name=?2,domain=?3,query=?4,min_price=?5,max_price=?6,city_id=?7,city_name=?8,distance=?9,category_id=?10,sort=?11,exclude=?12,interval_s=?13,notify_drops=?14,target_id=?15,filters=?16,
               last_error=NULL WHERE id=?1",
            params![s.id, s.name, s.domain, s.query, s.min_price, s.max_price, s.city_id, s.city_name, s.distance, s.category_id, s.sort, s.exclude, s.interval_s.max(60), s.notify_drops as i64, s.target_id, serde_json::to_string(&s.filters)?],
        )?;
        if reset {
            self.c().execute("UPDATE searches SET seeded_at=NULL WHERE id=?1", [s.id])?;
            self.c().execute("DELETE FROM listings WHERE search_id=?1", [s.id])?;
            self.c().execute("DELETE FROM price_history WHERE search_id=?1", [s.id])?;
        }
        if reset || resort {
            // another order means other pages: loading starts over (listings already here are skipped)
            self.c().execute("DELETE FROM search_loads WHERE search_id=?1", [s.id])?;
        }
        if reset {
            self.c().execute("UPDATE searches SET load_target=0, last_ok=NULL WHERE id=?1", [s.id])?;
        } else if more_phrases {
            // older ads of the new phrase are not news
            self.c().execute("UPDATE searches SET seeded_at=MAX(COALESCE(seeded_at,''),?2) WHERE id=?1 AND seeded_at IS NOT NULL", params![s.id, now()])?;
        }
        Ok(())
    }
    pub fn listing_ids(&self, search_id: i64) -> Result<std::collections::HashSet<i64>> {
        let c = self.c();
        let mut st = c.prepare("SELECT listing_id FROM listings WHERE search_id=?1")?;
        let v = st.query_map([search_id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }
    /// Older results loaded in the background: stored silently, never replacing what is already here. Returns how many were new.
    /// An ad created after `fresh_after` is not old: it is left for the next check, which announces it.
    pub fn add_loaded(&self, search_id: i64, items: &[Listing], fresh_after: Option<&str>) -> Result<usize> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let mut n = 0;
        for l in items {
            let known: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM listings WHERE search_id=?1 AND listing_id=?2)", params![search_id, l.id], |r| r.get(0))?;
            if known {
                continue;
            }
            let fresh = fresh_after.is_some_and(|t| l.created.as_deref().is_some_and(|c| is_after(c, t)));
            insert_listing(&tx, search_id, l, !fresh)?;
            // it was never on the first page: its first appearance there is not a comeback
            tx.execute("UPDATE listings SET last_seen=NULL WHERE search_id=?1 AND listing_id=?2", params![search_id, l.id])?;
            n += 1;
        }
        tx.commit()?;
        Ok(n)
    }
    /// What the ad's own page added (parameters, full text, address, pictures); known values are not lost.
    pub fn save_details(&self, domain: &str, listing_id: i64, d: &crate::kaspi::classifieds::AdDetails) -> Result<()> {
        let c = self.c();
        let old: Option<String> = c.query_row("SELECT attrs FROM listings WHERE domain IS ?1 AND listing_id=?2 ORDER BY rowid DESC LIMIT 1", params![domain, listing_id], |r| r.get(0)).optional()?.flatten();
        let photos = if d.photos.is_empty() { None } else { Some(serde_json::to_string(&d.photos)?) };
        c.execute(
            "UPDATE listings SET detailed=1, attrs=COALESCE(?3,attrs), state=COALESCE(?4,state), description=COALESCE(?5,description), address=COALESCE(?6,address), photos=COALESCE(?7,photos),
               views=COALESCE(?8,views), seller=COALESCE(?9,seller), seller_since=COALESCE(?10,seller_since), business=COALESCE(?11,business) WHERE domain IS ?1 AND listing_id=?2",
            params![domain, listing_id, attrs_json(&merge_attrs(old.as_deref(), &d.attrs)), d.state, d.description, d.address, photos, d.views, d.seller_name, d.seller_since, d.is_business],
        )?;
        Ok(())
    }
    pub fn needs_details(&self, domain: &str, listing_id: i64) -> Result<bool> {
        Ok(self.c().query_row("SELECT detailed FROM listings WHERE domain IS ?1 AND listing_id=?2 ORDER BY rowid DESC LIMIT 1", params![domain, listing_id], |r| r.get::<_, i64>(0)).optional()? == Some(0))
    }
    pub fn searches(&self) -> Result<Vec<Search>> {
        let c = self.c();
        let mut st = c.prepare(&format!("SELECT {SEARCH_COLS} FROM searches ORDER BY id"))?;
        let v = st.query_map([], row_search)?.collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }
    pub fn search(&self, id: i64) -> Result<Option<Search>> {
        Ok(self.c().query_row(&format!("SELECT {SEARCH_COLS} FROM searches WHERE id=?1"), [id], row_search).optional()?)
    }
    pub fn set_search_active(&self, id: i64, on: bool) -> Result<()> {
        self.c().execute("UPDATE searches SET active=?2 WHERE id=?1", params![id, on as i64])?;
        Ok(())
    }
    pub fn set_search_silent(&self, id: i64) -> Result<()> {
        self.c().execute("UPDATE searches SET silent=1 WHERE id=?1", [id])?;
        Ok(())
    }
    pub fn delete_search(&self, id: i64) -> Result<()> {
        let c = self.c();
        // price_history has no foreign key: clean it explicitly, otherwise it grows forever
        c.execute("DELETE FROM price_history WHERE search_id=?1", [id])?;
        c.execute("DELETE FROM searches WHERE id=?1", [id])?;
        Ok(())
    }
    pub fn mark_run(&self, id: i64, error: Option<&str>) -> Result<()> {
        self.c().execute("UPDATE searches SET last_run=?2, last_error=?3, last_ok=CASE WHEN ?3 IS NULL THEN ?2 ELSE last_ok END WHERE id=?1", params![id, now(), error])?;
        Ok(())
    }

    // ---- reference data (per-domain caches) ----
    pub fn save_cities(&self, domain: &str, cities: &[City]) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        for x in cities {
            tx.execute(
                "INSERT INTO cities(domain,id,name,region_id,region,lat,lon,municipality) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(domain,id) DO UPDATE SET name=?3,region_id=?4,region=?5,lat=?6,lon=?7,municipality=?8",
                params![domain, x.id, x.name, x.region_id, x.region, x.lat, x.lon, x.municipality],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn find_cities(&self, domain: &str, text: &str, limit: i64) -> Result<Vec<City>> {
        let c = self.c();
        let mut s = c.prepare("SELECT id,name,region_id,region,lat,lon,municipality FROM cities WHERE domain=?1 AND name LIKE ?2 ESCAPE '\\' COLLATE NOCASE ORDER BY name LIMIT ?3")?;
        let like = format!("{}%", text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let v = s
            .query_map(params![domain, like, limit], |r| Ok(City { id: r.get(0)?, name: r.get(1)?, region_id: r.get(2)?, region: r.get(3)?, lat: r.get(4)?, lon: r.get(5)?, municipality: r.get(6)? }))?
            .collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }
    pub fn city_known(&self, domain: &str, id: i64) -> Result<bool> {
        Ok(self.c().query_row("SELECT EXISTS(SELECT 1 FROM cities WHERE domain=?1 AND id=?2)", params![domain, id], |r| r.get(0))?)
    }
    /// A city id already referenced by a saved search of this domain (e.g. from before the cache existed).
    pub fn city_in_use(&self, domain: &str, id: i64) -> Result<bool> {
        Ok(self.c().query_row("SELECT EXISTS(SELECT 1 FROM searches WHERE domain=?1 AND city_id=?2)", params![domain, id], |r| r.get(0))?)
    }
    pub fn replace_categories(&self, domain: &str, cats: &[Category]) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM categories WHERE domain=?1", [domain])?;
        for x in cats {
            tx.execute("INSERT INTO categories(domain,id,parent_id,name,path,depth) VALUES(?1,?2,?3,?4,?5,?6)", params![domain, x.id, x.parent_id, x.name, x.path, x.depth])?;
        }
        tx.execute("INSERT INTO refs_meta(domain,kind,updated_at) VALUES(?1,'categories',?2) ON CONFLICT(domain,kind) DO UPDATE SET updated_at=?2", params![domain, now()])?;
        tx.commit()?;
        Ok(())
    }
    pub fn categories(&self, domain: &str, name_like: Option<&str>) -> Result<Vec<Category>> {
        let c = self.c();
        let mut s = c.prepare("SELECT id,parent_id,name,path,depth FROM categories WHERE domain=?1 AND (?2 IS NULL OR name LIKE '%'||?2||'%' COLLATE NOCASE) ORDER BY path")?;
        let v = s
            .query_map(params![domain, name_like], |r| Ok(Category { id: r.get(0)?, parent_id: r.get(1)?, name: r.get(2)?, path: r.get(3)?, depth: r.get(4)? }))?
            .collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }
    pub fn category_known(&self, domain: &str, id: i64) -> Result<bool> {
        Ok(self.c().query_row("SELECT EXISTS(SELECT 1 FROM categories WHERE domain=?1 AND id=?2)", params![domain, id], |r| r.get(0))?)
    }
    /// Cached filter catalogue of a marketplace and when it was fetched.
    pub fn filter_catalog_load(&self, domain: &str) -> Result<Option<(String, Vec<crate::olx::attrs::FilterDef>)>> {
        let row: Option<(String, String)> = self.c().query_row("SELECT fetched_at, body FROM filter_catalog WHERE domain=?1", [domain], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        Ok(row.and_then(|(at, body)| serde_json::from_str(&body).ok().map(|d| (at, d))))
    }
    pub fn filter_catalog_save(&self, domain: &str, defs: &[crate::olx::attrs::FilterDef]) -> Result<()> {
        self.c().execute(
            "INSERT INTO filter_catalog(domain,fetched_at,defs,body) VALUES(?1,?2,?3,?4) ON CONFLICT(domain) DO UPDATE SET fetched_at=?2, defs=?3, body=?4",
            params![domain, now(), defs.len() as i64, serde_json::to_string(defs)?],
        )?;
        Ok(())
    }
    /// The category ids below `roots` (inclusive) in the cached tree.
    pub fn category_scope(&self, domain: &str, roots: &[i64]) -> Result<std::collections::HashSet<i64>> {
        let mut scope: std::collections::HashSet<i64> = roots.iter().copied().collect();
        let all = self.categories(domain, None)?;
        loop {
            let before = scope.len();
            for c in &all {
                if c.parent_id.is_some_and(|p| scope.contains(&p)) {
                    scope.insert(c.id);
                }
            }
            if scope.len() == before {
                return Ok(scope);
            }
        }
    }
    pub fn categories_loaded(&self, domain: &str) -> Result<bool> {
        Ok(self.c().query_row("SELECT EXISTS(SELECT 1 FROM refs_meta WHERE domain=?1 AND kind='categories')", [domain], |r| r.get(0))?)
    }

    // ---- listings ----
    /// First run: remember everything silently.
    ///
    /// `seeded_at` is the newest creation time among the remembered listings, i.e. OLX's own clock:
    /// anything created later is genuinely new, anything older that merely resurfaced is not. Using the
    /// computer's clock instead would swallow real alerts when it runs ahead and raise false ones when it
    /// lags. Without usable timestamps (no results) the local time is the fallback.
    pub fn seed(&self, search_id: i64, items: &[Listing]) -> Result<()> {
        self.seed_since(search_id, items, items)
    }

    /// Like [`seed`](Self::seed) when `items` are not the newest ones (another sort order): `newest` only sets the baseline.
    pub fn seed_since(&self, search_id: i64, items: &[Listing], newest: &[Listing]) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        for l in items {
            insert_listing(&tx, search_id, l, true)?;
        }
        let ceiling = chrono::Utc::now() + chrono::Duration::days(1); // ignore bogus far-future dates
        let baseline = newest
            .iter()
            .chain(items)
            .filter_map(|l| l.created.as_deref().and_then(|c| chrono::DateTime::parse_from_rfc3339(c).ok()))
            .filter(|d| d.with_timezone(&chrono::Utc) <= ceiling)
            .max()
            .map(|d| d.to_rfc3339())
            .unwrap_or_else(now);
        tx.execute("UPDATE searches SET seeded_at=?2 WHERE id=?1", params![search_id, baseline])?;
        tx.commit()?;
        Ok(())
    }

    /// Diff against stored state. New items (by id, never by position) are inserted with
    /// notified=0 and returned together with already-stored-but-unsent ones (retry after failure).
    /// An item counts as new only if it was created after seeding, so old ads that merely
    /// bubbled up after a refresh do not trigger alerts.
    pub fn diff(&self, search: &Search, items: &[Listing]) -> Result<Vec<Pending>> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let seeded = search.seeded_at.clone().unwrap_or_default();
        let mut pending = vec![];
        for l in items {
            let excluded: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM listing_meta WHERE domain IS (SELECT domain FROM searches WHERE id=?1) AND listing_id=?2 AND excluded=1)",
                params![search.id, l.id],
                |r| r.get::<_, i64>(0),
            )? != 0;
            if excluded {
                continue; // deleted by the user: no refresh, no alert
            }
            type Known = (Option<f64>, i64, Option<String>, Option<String>);
            let existing: Option<Known> = tx
                .query_row(
                    "SELECT price,notified,last_seen,attrs FROM listings WHERE search_id=?1 AND listing_id=?2",
                    params![search.id, l.id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            match existing {
                None => {
                    let fresh = l.created.as_deref().map(|c| is_after(c, &seeded)).unwrap_or(true);
                    insert_listing(&tx, search.id, l, !fresh)?;
                    if fresh {
                        pending.push(Pending { listing: l.clone(), old_price: None, reappeared: false });
                    }
                }
                Some((old, notified, last_seen, attrs)) => {
                    let away = last_seen
                        .as_deref()
                        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                        .is_some_and(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_hours() >= REAPPEAR_AFTER_HOURS);
                    tx.execute("UPDATE listings SET last_seen=?3, attrs=COALESCE(?4, attrs), refreshed=COALESCE(?5, refreshed) WHERE search_id=?1 AND listing_id=?2", params![search.id, l.id, now(), attrs_json(&merge_attrs(attrs.as_deref(), &l.attrs)), l.refreshed])?;
                    save_realty(&tx, search.id, l)?;
                    let dropped = matches!((old, l.price), (Some(o), Some(n)) if n < o) && search.notify_drops;
                    if notified == 0 {
                        pending.push(Pending { listing: l.clone(), old_price: None, reappeared: false });
                    } else if dropped {
                        // persisted by mark_delivered() only after Telegram accepted it
                        pending.push(Pending { listing: l.clone(), old_price: old, reappeared: away });
                    } else {
                        if away {
                            pending.push(Pending { listing: l.clone(), old_price: None, reappeared: true });
                        }
                        if let (Some(o), Some(n)) = (old, l.price)
                            && n != o
                        {
                            tx.execute("UPDATE listings SET price=?3 WHERE search_id=?1 AND listing_id=?2", params![search.id, l.id, n])?;
                            tx.execute("INSERT INTO price_history VALUES(?1,?2,?3,?4)", params![search.id, l.id, n, now()])?;
                        }
                    }
                }
            }
        }
        tx.commit()?;
        Ok(pending)
    }

    /// Only call after Telegram accepted the message.
    pub fn mark_notified(&self, search_id: i64, listing_id: i64) -> Result<()> {
        self.c().execute("UPDATE listings SET notified=1 WHERE search_id=?1 AND listing_id=?2", params![search_id, listing_id])?;
        Ok(())
    }

    /// Record a delivered alert; for a price drop also stores the new price.
    pub fn mark_delivered(&self, search_id: i64, p: &Pending) -> Result<()> {
        self.mark_notified(search_id, p.listing.id)?;
        if p.old_price.is_some() {
            let c = self.c();
            c.execute("UPDATE listings SET price=?3 WHERE search_id=?1 AND listing_id=?2", params![search_id, p.listing.id, p.listing.price])?;
            c.execute("INSERT INTO price_history VALUES(?1,?2,?3,?4)", params![search_id, p.listing.id, p.listing.price, now()])?;
        }
        Ok(())
    }

    // ---- sent notifications ----
    pub fn tg_message_save(&self, bot_id: i64, chat_id: i64, m: crate::telegram::Sent, domain: &str, listing_id: i64, headline: &str) -> Result<()> {
        if m.message_id == 0 {
            return Ok(()); // Telegram did not say which message it is: it cannot be edited later
        }
        let c = self.c();
        c.execute(
            "INSERT OR REPLACE INTO tg_messages(bot_id,chat_id,message_id,domain,listing_id,has_photo,headline,sent_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![bot_id, chat_id, m.message_id, domain, listing_id, m.has_photo, headline, now()],
        )?;
        // nobody scrolls back that far, and the table must not grow forever
        c.execute("DELETE FROM tg_messages WHERE sent_at < ?1", [(chrono::Utc::now() - chrono::Duration::days(60)).to_rfc3339()])?;
        Ok(())
    }
    /// `(bot, chat, message, headline)` of every remembered message about a listing.
    pub fn tg_messages_of(&self, domain: &str, listing_id: i64) -> Result<Vec<(i64, i64, crate::telegram::Sent, String)>> {
        let c = self.c();
        let mut s = c.prepare("SELECT bot_id,chat_id,message_id,has_photo,headline FROM tg_messages WHERE domain=?1 AND listing_id=?2 ORDER BY sent_at DESC, message_id DESC LIMIT 20")?;
        let v = s
            .query_map(params![domain, listing_id], |r| Ok((r.get(0)?, r.get(1)?, crate::telegram::Sent { message_id: r.get(2)?, has_photo: r.get(3)? }, r.get(4)?)))?
            .collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }

    pub fn recent_listings(&self, search_id: i64, n: i64) -> Result<Vec<RecentListing>> {
        let c = self.c();
        let mut s = c.prepare("SELECT listing_id,title,price,currency,url FROM listings WHERE search_id=?1 ORDER BY first_seen DESC, listing_id DESC LIMIT ?2")?;
        let v = s
            .query_map(params![search_id, n], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }
}

fn is_after(created: &str, seeded: &str) -> bool {
    match (chrono::DateTime::parse_from_rfc3339(created), chrono::DateTime::parse_from_rfc3339(seeded)) {
        (Ok(a), Ok(b)) => a >= b,
        _ => true,
    }
}

/// The ad's parameters as stored (`None` when the source gave none, so an earlier value is kept).
fn attrs_json(a: &[(String, String)]) -> Option<String> {
    (!a.is_empty()).then(|| serde_json::to_string(a).unwrap_or_default())
}

/// Stored parameters updated with fresh ones: the list page knows fewer of them than the ad's own page.
fn merge_attrs(stored: Option<&str>, fresh: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = stored.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    for (k, v) in fresh {
        match out.iter_mut().find(|x| x.0 == *k) {
            Some(x) => x.1 = v.clone(),
            None => out.push((k.clone(), v.clone())),
        }
    }
    out
}

/// Stores the typed facts of a real estate ad (one row per site and ad, whatever the number of searches that found it).
fn save_realty(tx: &rusqlite::Transaction, search_id: i64, l: &Listing) -> Result<()> {
    let Some(f) = &l.realty else { return Ok(()) };
    let (Some(deal), Some(property)) = (f.deal, f.property) else { return Ok(()) };
    tx.execute(
        "INSERT OR REPLACE INTO realty_facts(domain,listing_id,deal,property,rooms,area_m2,floor,floors,year_built,building,market,renovation,housing_class,district,lat,lon,previous_price,plot,parser_version)
         VALUES((SELECT domain FROM searches WHERE id=?1),?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
        params![search_id, l.id, deal.key(), property.key(), f.rooms, f.area_m2, f.floor, f.floors, f.year_built, f.building, f.market, f.renovation, f.housing_class, f.district, f.lat, f.lon, f.previous_price, f.plot, crate::realty::PARSER_VERSION],
    )?;
    Ok(())
}

fn insert_listing(tx: &rusqlite::Transaction, search_id: i64, l: &Listing, notified: bool) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO listings(search_id,listing_id,title,url,price,currency,city,created,first_seen,notified,
           domain,state,exchange,business,seller,description,photo,last_seen,price_local,photos,attrs,address,refreshed)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,(SELECT domain FROM searches WHERE id=?1),?11,?12,?13,?14,?15,?16,?9,?17,?18,?19,?20,?21)",
        params![search_id, l.id, l.title, l.url, l.price, l.currency, l.city, l.created, now(), notified as i64,
                l.state, l.exchange, l.business, l.seller, l.description, l.photo, l.price_local, serde_json::to_string(&l.photos)?, attrs_json(&l.attrs), l.address, l.refreshed],
    )?;
    tx.execute("INSERT INTO price_history VALUES(?1,?2,?3,?4)", params![search_id, l.id, l.price, now()])?;
    save_realty(tx, search_id, l)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(id: i64, price: f64, created: &str) -> Listing {
        Listing { id, title: format!("t{id}"), url: "u".into(), price: Some(price), currency: Some("PLN".into()), city: None, created: Some(created.into()), photo: None, promoted: false, ..Default::default() }
    }
    fn mk(st: &Store, name: &str) -> Search {
        let id = st.add_search(&Search { name: name.into(), domain: "olx.pl".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, notify_drops: true, active: true, ..Default::default() }).unwrap();
        st.search(id).unwrap().unwrap()
    }

    fn flat(id: i64, area: f64) -> Listing {
        let facts = crate::realty::Facts { deal: Some(crate::realty::Deal::Sale), property: Some(crate::realty::Property::Flat), rooms: Some(2), area_m2: Some(area), floor: Some(3), ..Default::default() };
        Listing { realty: Some(facts), ..l(id, 30_000_000.0, "2030-01-01T00:00:00+00:00") }
    }
    type FactsRow = (String, i64, String, Option<f64>, Option<i64>, i64);
    fn facts_rows(st: &Store) -> Vec<FactsRow> {
        let c = st.c();
        let mut q = c.prepare("SELECT domain,listing_id,deal,area_m2,floors,parser_version FROM realty_facts ORDER BY listing_id").unwrap();
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).unwrap().map(Result::unwrap).collect()
    }

    #[test]
    fn real_estate_facts_are_stored_once_per_ad_and_follow_the_newest_reading() {
        let st = Store::memory().unwrap();
        let (a, b) = (mk(&st, "a"), mk(&st, "b"));
        st.seed(a.id, &[l(5, 1.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        st.diff(&a, &[flat(1, 57.0), l(2, 5.0, "2030-01-01T00:00:00+00:00")]).unwrap();
        assert_eq!(facts_rows(&st), [("olx.pl".to_string(), 1, "sale".to_string(), Some(57.0), None, crate::realty::PARSER_VERSION)], "only the flat has a row; unknown stays NULL");
        // the same ad found by another search, then read again with a corrected area: still one row, newest values
        st.seed(b.id, &[l(6, 1.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        st.diff(&b, &[flat(1, 58.5)]).unwrap();
        st.diff(&a, &[flat(1, 58.5)]).unwrap();
        let rows = facts_rows(&st);
        assert_eq!((rows.len(), rows[0].3), (1, Some(58.5)));
    }

    #[test]
    fn a_database_from_before_realty_facts_gets_the_table_and_keeps_its_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        {
            let c = Connection::open(&path).unwrap();
            for (_, sql) in &MIGRATIONS[..12] {
                c.execute_batch(sql).unwrap();
            }
            c.pragma_update(None, "user_version", 12i64).unwrap();
            c.execute_batch("INSERT INTO searches(name,domain,query) VALUES('s','olx.kz','q'); INSERT INTO listings(search_id,listing_id,title,url,price,first_seen,notified,domain) VALUES(1,9,'t','u',10,'2020-01-01T00:00:00+00:00',1,'olx.kz');").unwrap();
        }
        let st = Store::open(&path).unwrap();
        assert!(facts_rows(&st).is_empty());
        assert_eq!(st.recent_listings(1, 5).unwrap()[0].0, 9);
        assert!(st.c().execute("INSERT INTO realty_facts(domain,listing_id,deal,property,parser_version) VALUES('x',1,'barter','flat',1)", []).is_err(), "an unknown deal is refused");
    }

    #[test]
    fn first_run_is_silent_then_new_by_id() {
        let st = Store::memory().unwrap();
        let s = mk(&st, "a");
        st.seed(s.id, &[l(1, 10.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        let s = st.search(s.id).unwrap().unwrap();
        assert!(s.seeded_at.is_some());
        // same item again: nothing
        assert!(st.diff(&s, &[l(1, 10.0, "2020-01-01T00:00:00+00:00")]).unwrap().is_empty());
        // old ad that surfaces after a refresh (created before the newest remembered one): silent
        assert!(st.diff(&s, &[l(2, 5.0, "2019-12-31T00:00:00+00:00")]).unwrap().is_empty());
        // truly new (created after seeding), regardless of position in list
        let p = st.diff(&s, &[l(1, 10.0, "2020-01-01T00:00:00+00:00"), l(3, 7.0, "2999-01-01T00:00:00+00:00")]).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].listing.id, 3);
    }

    #[test]
    fn newness_follows_olx_time_not_the_computers_clock() {
        // all dates below are in the past for this machine: a wall-clock baseline would call every one of them old
        let st = Store::memory().unwrap();
        let s = mk(&st, "a");
        st.seed(s.id, &[l(1, 1.0, "2026-01-01T10:00:00+00:00")]).unwrap();
        assert_eq!(st.search(s.id).unwrap().unwrap().seeded_at.as_deref(), Some("2026-01-01T10:00:00+00:00"));
        let s = st.search(s.id).unwrap().unwrap();
        let p = st.diff(&s, &[l(2, 1.0, "2026-01-01T10:30:00+00:00"), l(3, 1.0, "2026-01-01T09:00:00+00:00")]).unwrap();
        assert_eq!(p.iter().map(|p| p.listing.id).collect::<Vec<_>>(), vec![2], "newer than the newest remembered: alert; older bump: silent");
        // a bogus far-future date cannot silence everything that follows
        let s2 = mk(&st, "b");
        st.seed(s2.id, &[l(5, 1.0, "2999-01-01T00:00:00+00:00"), l(6, 1.0, "2026-02-01T00:00:00+00:00")]).unwrap();
        assert_eq!(st.search(s2.id).unwrap().unwrap().seeded_at.as_deref(), Some("2026-02-01T00:00:00+00:00"));
        // nothing to learn from an empty result: fall back to local time
        let s3 = mk(&st, "c");
        st.seed(s3.id, &[]).unwrap();
        let at = chrono::DateTime::parse_from_rfc3339(st.search(s3.id).unwrap().unwrap().seeded_at.as_deref().unwrap()).unwrap();
        assert!((chrono::Utc::now() - at.with_timezone(&chrono::Utc)).num_seconds().abs() < 5);
    }

    #[test]
    fn unsent_is_retried_and_dedup_is_per_search() {
        let st = Store::memory().unwrap();
        let (a, b) = (mk(&st, "a"), mk(&st, "b"));
        st.seed(a.id, &[]).unwrap();
        st.seed(b.id, &[]).unwrap();
        let (a, b) = (st.search(a.id).unwrap().unwrap(), st.search(b.id).unwrap().unwrap());
        let it = l(9, 1.0, "2999-01-01T00:00:00+00:00");
        assert_eq!(st.diff(&a, std::slice::from_ref(&it)).unwrap().len(), 1);
        // not marked notified (send failed) -> returned again
        assert_eq!(st.diff(&a, std::slice::from_ref(&it)).unwrap().len(), 1);
        st.mark_notified(a.id, 9).unwrap();
        assert!(st.diff(&a, std::slice::from_ref(&it)).unwrap().is_empty());
        // search b has its own state for the same listing id
        assert_eq!(st.diff(&b, &[it]).unwrap().len(), 1);
    }

    #[test]
    fn price_drop_detected() {
        let st = Store::memory().unwrap();
        let s = mk(&st, "a");
        st.seed(s.id, &[l(1, 100.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        let s = st.search(s.id).unwrap().unwrap();
        let p = st.diff(&s, &[l(1, 80.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].old_price, Some(100.0));
        // delivery failed -> the drop is reported again
        assert_eq!(st.diff(&s, &[l(1, 80.0, "2020-01-01T00:00:00+00:00")]).unwrap().len(), 1);
        st.mark_delivered(s.id, &p[0]).unwrap();
        assert!(st.diff(&s, &[l(1, 80.0, "2020-01-01T00:00:00+00:00")]).unwrap().is_empty());
    }

    #[test]
    fn excluded_listings_are_ignored_by_searches_until_restored() {
        let st = Store::memory().unwrap();
        let s = mk(&st, "a");
        st.seed(s.id, &[l(1, 100.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        let s = st.search(s.id).unwrap().unwrap();
        st.set_excluded("olx.pl", 1, true).unwrap();
        // a price drop of an excluded ad raises no alert and is not recorded; an excluded new ad is not even stored
        assert!(st.diff(&s, &[l(1, 50.0, "2020-01-01T00:00:00+00:00"), l(2, 5.0, "2999-01-01T00:00:00+00:00")]).unwrap().len() == 1);
        st.set_excluded("olx.pl", 2, true).unwrap();
        assert!(st.diff(&s, &[l(2, 4.0, "2999-01-01T00:00:00+00:00")]).unwrap().is_empty());
        assert_eq!(st.restore_excluded().unwrap(), 2);
        let p = st.diff(&s, &[l(1, 40.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        assert_eq!(p[0].old_price, Some(100.0), "the stored price was left untouched while excluded");
    }

    #[test]
    fn cosmetic_edit_keeps_history_filter_edit_resets() {
        let st = Store::memory().unwrap();
        let s = mk(&st, "a");
        st.seed(s.id, &[l(1, 1.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        let mut s = st.search(s.id).unwrap().unwrap();
        s.name = "renamed".into();
        st.update_search(&s).unwrap();
        let s2 = st.search(s.id).unwrap().unwrap();
        assert!(s2.seeded_at.is_some() && s2.total_listings == 1);
        s.max_price = Some(5.0);
        st.update_search(&s).unwrap();
        let s3 = st.search(s.id).unwrap().unwrap();
        assert!(s3.seeded_at.is_none() && s3.total_listings == 0);
    }

    #[test]
    fn v01_database_migrates_without_data_loss_and_backs_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        {
            // exactly what v0.1 created: schema 001, user_version 0
            let c = Connection::open(&path).unwrap();
            c.execute_batch(include_str!("../migrations/001_init.sql")).unwrap();
            c.execute_batch(
                "INSERT INTO bots(id,name,token) VALUES(1,'b','1:T');
                 INSERT INTO targets(bot_id,chat_id,approved) VALUES(1,42,1);
                 INSERT INTO searches(name,domain,query,target_id,seeded_at) VALUES('s','olx.pl','rower',1,'2020-01-01T00:00:00+00:00');
                 INSERT INTO listings(search_id,listing_id,title,url,price,first_seen,notified) VALUES(1,77,'t','u',10,'2020-01-01T00:00:00+00:00',1);
                 INSERT INTO price_history VALUES(1,77,10,'2020-01-01T00:00:00+00:00');",
            )
            .unwrap();
            assert_eq!(schema_version(&c).unwrap(), 0);
        }
        let st = Store::open(&path).unwrap();
        let s = st.search(1).unwrap().unwrap();
        assert_eq!((s.query.as_str(), s.total_listings), ("rower", 1));
        assert_eq!(s.filters, Filters::default());
        assert_eq!(st.bot_token(1).unwrap().as_deref(), Some("1:T"));
        assert_eq!(st.recent_listings(1, 5).unwrap()[0].0, 77);
        {
            let c = st.c();
            assert_eq!(schema_version(&c).unwrap(), MIGRATIONS.len());
            // listing got its domain backfilled from the search
            let d: String = c.query_row("SELECT domain FROM listings WHERE listing_id=77", [], |r| r.get(0)).unwrap();
            assert_eq!(d, "olx.pl");
        }
        drop(st);
        let bak = dir.path().join("old.db.bak-v0");
        assert!(bak.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&bak).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // reopening is a no-op; a newer database is refused instead of corrupted
        Store::open(&path).unwrap();
        let mut c = Connection::open(&path).unwrap();
        c.pragma_update(None, "user_version", 99i64).unwrap();
        assert!(migrate(&mut c, Some(&path)).is_err());
    }

    #[test]
    fn the_ads_parameters_are_stored_read_back_and_kept_when_a_later_poll_has_none() {
        let st = Store::memory().unwrap();
        let s = mk(&st, "a");
        st.seed(s.id, &[l(1, 10.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        assert!(st.listing_row(&s.domain, 1).unwrap().unwrap().attrs.is_empty(), "listings seen before the parameters existed have none");
        let with = Listing { attrs: vec![("Комнат".into(), "2".into())], ..l(1, 10.0, "2020-01-01T00:00:00+00:00") };
        st.diff(&s, &[with]).unwrap();
        assert_eq!(st.listing_row(&s.domain, 1).unwrap().unwrap().attrs, [("Комнат".to_string(), "2".to_string())], "filled in on the next poll");
        st.diff(&s, &[l(1, 10.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        assert_eq!(st.listing_row(&s.domain, 1).unwrap().unwrap().attrs.len(), 1, "an answer without parameters does not erase them");
    }

    #[test]
    fn reference_ids_are_scoped_per_domain() {
        let st = Store::memory().unwrap();
        let c = City { id: 5, name: "Krak\u{f3}w".into(), region_id: Some(4), region: Some("M".into()), lat: None, lon: None, municipality: None };
        st.save_cities("olx.pl", std::slice::from_ref(&c)).unwrap();
        assert!(st.city_known("olx.pl", 5).unwrap());
        assert!(!st.city_known("olx.kz", 5).unwrap(), "same id on another market is a different (unknown) city");
        assert_eq!(st.find_cities("olx.pl", "krak", 10).unwrap().len(), 1);
        assert!(st.find_cities("olx.kz", "krak", 10).unwrap().is_empty());
        let cat = Category { id: 37, parent_id: None, name: "Electronics".into(), path: "/e".into(), depth: 1 };
        st.replace_categories("olx.kz", &[cat]).unwrap();
        assert!(st.category_known("olx.kz", 37).unwrap() && !st.category_known("olx.pl", 37).unwrap());
        assert!(st.categories_loaded("olx.kz").unwrap() && !st.categories_loaded("olx.pl").unwrap());
        assert_eq!(st.categories("olx.kz", Some("electr")).unwrap().len(), 1);
    }

    #[test]
    fn deleting_or_resetting_a_search_leaves_no_price_history_behind() {
        let st = Store::memory().unwrap();
        let (a, b) = (mk(&st, "a"), mk(&st, "b"));
        st.seed(a.id, &[l(1, 10.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        st.seed(b.id, &[l(1, 10.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        let count = |sid: i64| -> i64 { st.c().query_row("SELECT COUNT(*) FROM price_history WHERE search_id=?1", [sid], |r| r.get(0)).unwrap() };
        assert_eq!((count(a.id), count(b.id)), (1, 1));
        st.delete_search(a.id).unwrap();
        assert_eq!((count(a.id), count(b.id)), (0, 1), "only the deleted search's history goes");
        let mut s = st.search(b.id).unwrap().unwrap();
        s.max_price = Some(5.0); // a filter change resets the search
        st.update_search(&s).unwrap();
        assert_eq!(count(b.id), 0);
    }

    #[test]
    fn listing_that_comes_back_after_two_days_is_flagged_once() {
        let st = Store::memory().unwrap();
        let s = mk(&st, "a");
        st.seed(s.id, &[l(1, 100.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        let s = st.search(s.id).unwrap().unwrap();
        let same = [l(1, 100.0, "2020-01-01T00:00:00+00:00")];
        assert!(st.diff(&s, &same).unwrap().is_empty(), "seen a moment ago: nothing");
        let ago = |h: i64| (chrono::Utc::now() - chrono::Duration::hours(h)).to_rfc3339();
        st.c().execute("UPDATE listings SET last_seen=?1", [ago(REAPPEAR_AFTER_HOURS - 2)]).unwrap();
        assert!(st.diff(&s, &same).unwrap().is_empty(), "47 h away is not enough");
        st.c().execute("UPDATE listings SET last_seen=?1", [ago(REAPPEAR_AFTER_HOURS + 1)]).unwrap();
        let p = st.diff(&s, &same).unwrap();
        assert_eq!(p.len(), 1);
        assert!(p[0].reappeared && p[0].old_price.is_none());
        assert!(st.diff(&s, &same).unwrap().is_empty(), "last_seen was refreshed: no repeat");
        // returning with a lower price: one alert that is both a drop and a comeback
        st.c().execute("UPDATE listings SET last_seen=?1", [ago(REAPPEAR_AFTER_HOURS + 5)]).unwrap();
        let p = st.diff(&s, &[l(1, 80.0, "2020-01-01T00:00:00+00:00")]).unwrap();
        assert_eq!(p.len(), 1);
        assert!(p[0].reappeared && p[0].old_price == Some(100.0));
    }
}
