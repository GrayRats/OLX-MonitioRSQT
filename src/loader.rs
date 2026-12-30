//! Background loading of a search's results: page by page, every page stored at once, so neither an error nor a restart
//! loses anything. One row of `search_loads` per request (phrase × city × category) says how far it has been read; what
//! could not be read is tried again later without holding up the other requests, and a list the site cuts off is never
//! called complete.
use crate::core::Core;
use crate::errors::HttpError;
use crate::filters;
use crate::olx::{profile::SourceKind, Listing, Query, Sort, MAX_OFFSET};
use crate::store::{Search, Store};
use anyhow::Result;
use rusqlite::params;
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;

/// Listings the first run gathers.
pub const FIRST_LOAD: i64 = 300;
/// One "page" of listings: what "load more" adds and the table shows at a time.
pub const PAGE: i64 = 50;
/// With a publication period everything back to its start is wanted, up to what the table can show.
pub const PERIOD_LOAD: i64 = crate::listings::MAX_ROWS as i64;
/// Price ranges made of one request that the site cuts off.
const MAX_RANGES: usize = 12;
/// Fewer known prices than this do not tell where to cut.
const MIN_PRICES: usize = 10;

/// Pause before the next try after `attempt` failures in a row; `None` = give up until the user asks.
pub fn retry_delay_secs(attempt: u32) -> Option<u64> {
    [30, 120, 600, 3600].get((attempt as usize).checked_sub(1)?).copied()
}

/// How far one request of a search has been read.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Load {
    #[serde(skip)]
    pub qkey: String,
    /// `qkey` of the request this price range belongs to (its own for a whole request).
    #[serde(skip)]
    pub base: String,
    pub label: String,
    pub price_from: Option<f64>,
    pub price_to: Option<f64>,
    #[serde(skip)]
    pub next: u32,
    /// Results read on the site, before the local filters.
    pub scanned: i64,
    /// Listings this request added.
    pub matched: i64,
    pub total: Option<i64>,
    pub oldest: Option<String>,
    /// open / waiting / complete / limited / failed
    pub status: String,
    #[serde(skip)]
    pub split: bool,
    pub attempts: u32,
    pub retry_at: Option<String>,
    pub error: Option<String>,
}

impl Load {
    fn new(qkey: String, base: String, label: String) -> Self {
        Self { qkey, base, label, status: "open".into(), ..Default::default() }
    }
    fn due(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        match self.status.as_str() {
            "open" => true,
            "waiting" => self.retry_at.as_deref().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).is_none_or(|t| t <= now),
            _ => false,
        }
    }
    fn is_range(&self) -> bool {
        self.qkey != self.base
    }
}

/// What the interface shows about the loading of a search.
#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    /// loading / waiting_retry / failed / site_limited / partial / complete / none
    pub state: &'static str,
    pub loaded: i64,
    pub target: i64,
    /// Results the site reports for all requests; `None` when one of them did not say. Phrases may share results.
    pub found: Option<i64>,
    /// The site says "at least": it does not count further.
    pub found_is_minimum: bool,
    /// Several phrases: a listing found by two of them is counted twice.
    pub found_is_maximum: bool,
    pub scanned: i64,
    pub oldest: Option<String>,
    pub retry_at: Option<String>,
    pub requests: Vec<Load>,
}

impl Store {
    pub fn loads(&self, search_id: i64) -> Result<Vec<Load>> {
        let c = self.c();
        let mut st = c.prepare("SELECT qkey,base,label,price_from,price_to,next_offset,scanned,matched,total,oldest,status,split,attempts,retry_at,error FROM search_loads WHERE search_id=?1 ORDER BY rowid")?;
        let v = st
            .query_map([search_id], |r| {
                Ok(Load {
                    qkey: r.get(0)?,
                    base: r.get(1)?,
                    label: r.get(2)?,
                    price_from: r.get(3)?,
                    price_to: r.get(4)?,
                    next: r.get(5)?,
                    scanned: r.get(6)?,
                    matched: r.get(7)?,
                    total: r.get(8)?,
                    oldest: r.get(9)?,
                    status: r.get(10)?,
                    split: r.get(11)?,
                    attempts: r.get(12)?,
                    retry_at: r.get(13)?,
                    error: r.get(14)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn save_load(&self, search_id: i64, l: &Load) -> Result<()> {
        // an edit of the search may have removed the search meanwhile: then there is nothing to remember
        self.c().execute(
            "INSERT INTO search_loads(search_id,qkey,base,label,price_from,price_to,next_offset,scanned,matched,total,oldest,status,split,attempts,retry_at,error,updated_at)
             SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17 WHERE EXISTS(SELECT 1 FROM searches WHERE id=?1)
             ON CONFLICT(search_id,qkey) DO UPDATE SET label=excluded.label,next_offset=excluded.next_offset,scanned=excluded.scanned,matched=excluded.matched,total=excluded.total,
               oldest=excluded.oldest,status=excluded.status,split=excluded.split,attempts=excluded.attempts,retry_at=excluded.retry_at,error=excluded.error,updated_at=excluded.updated_at",
            params![search_id, l.qkey, l.base, l.label, l.price_from, l.price_to, l.next, l.scanned, l.matched, l.total, l.oldest, l.status, l.split, l.attempts, l.retry_at, l.error, chrono::Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Rows for exactly these requests (`(qkey, label)`): new ones start from the beginning, those no longer asked are dropped.
    fn sync_loads(&self, search_id: i64, wanted: &[(String, String)]) -> Result<Vec<Load>> {
        let have = self.loads(search_id)?;
        for l in have.iter().filter(|l| !wanted.iter().any(|w| w.0 == l.base)) {
            self.c().execute("DELETE FROM search_loads WHERE search_id=?1 AND qkey=?2", params![search_id, l.qkey])?;
        }
        for (key, label) in wanted.iter().filter(|w| !have.iter().any(|l| l.qkey == w.0)) {
            self.save_load(search_id, &Load::new(key.clone(), key.clone(), label.clone()))?;
        }
        self.loads(search_id)
    }

    pub fn set_load_target(&self, search_id: i64, target: i64) -> Result<()> {
        self.c().execute("UPDATE searches SET load_target=?2 WHERE id=?1", params![search_id, target])?;
        Ok(())
    }

    /// Requests that waited or gave up are tried again at once.
    fn retry_loads(&self, search_id: i64) -> Result<()> {
        self.c().execute("UPDATE search_loads SET status='open', attempts=0, retry_at=NULL WHERE search_id=?1 AND status IN ('waiting','failed')", [search_id])?;
        Ok(())
    }

    fn known_prices(&self, search_id: i64, from: Option<f64>, to: Option<f64>) -> Result<Vec<f64>> {
        let c = self.c();
        let mut st = c.prepare("SELECT price_local FROM listings WHERE search_id=?1 AND price_local>0 AND (?2 IS NULL OR price_local>=?2) AND (?3 IS NULL OR price_local<=?3) ORDER BY price_local")?;
        let v = st.query_map(params![search_id, from, to], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn load_progress(&self, s: &Search) -> Result<Progress> {
        let loads = self.loads(s.id)?;
        let now = chrono::Utc::now();
        let any = |st: &str| loads.iter().any(|l| l.status == st);
        // a request cut into price ranges is judged by them, but ads without a price are in none of them
        let state = if loads.is_empty() {
            "none"
        } else if s.total_listings < s.load_target && loads.iter().any(|l| l.due(now)) {
            "loading"
        } else if s.total_listings < s.load_target && any("waiting") {
            "waiting_retry"
        } else if any("failed") {
            "failed"
        } else if any("open") || any("waiting") {
            "partial"
        } else if any("limited") {
            "site_limited"
        } else {
            "complete"
        };
        let whole = || loads.iter().filter(|l| !l.is_range());
        Ok(Progress {
            state,
            loaded: s.total_listings,
            target: s.load_target,
            found: if loads.is_empty() { None } else { whole().map(|l| l.total).sum() },
            found_is_minimum: whole().any(|l| capped(&s.domain, l.total)),
            found_is_maximum: crate::text::split_phrases(&s.query).len() > 1,
            scanned: loads.iter().map(|l| l.scanned).sum(),
            oldest: loads.iter().filter_map(|l| l.oldest.clone()).min(),
            retry_at: loads.iter().filter(|l| l.status == "waiting").filter_map(|l| l.retry_at.clone()).min(),
            requests: loads,
        })
    }
}

/// The site stopped counting: there are at least this many.
fn capped(domain: &str, total: Option<i64>) -> bool {
    crate::olx::profile::registry().get(domain).is_some_and(|p| p.kind == SourceKind::Olx) && total.is_some_and(|t| t >= i64::from(MAX_OFFSET))
}

fn qkey(q: &Query) -> String {
    let text = format!("{:?}", (&q.domain, &q.query, q.min_price, q.max_price, q.city_id, q.distance, q.category_id, q.region_id, &q.states, &q.seller, &q.attrs, q.sort.api()));
    format!("{:016x}", crate::ai::fnv1a64(&text))
}

impl Core {
    /// The requests of a search in the order they are loaded in, with their stored state (price ranges included).
    async fn load_plan(&self, s: &Search) -> Result<Vec<(Load, Query)>> {
        let mut queries = filters::build_queries(s)?;
        // with a period only the newest-first order tells when its start is reached
        let sort = if filters::period_start(&s.filters, chrono::Utc::now()).is_some() { Sort::Newest } else { Sort::parse(&s.sort) };
        for q in &mut queries {
            q.sort = sort;
        }
        let wanted: Vec<_> = queries.iter().map(qkey).zip(filters::query_labels(s)).collect();
        let loads = self.store.sync_loads(s.id, &wanted)?;
        self.adapt_queries(&s.domain, &mut queries).await;
        Ok(loads
            .into_iter()
            .filter_map(|l| {
                let mut q = queries[wanted.iter().position(|w| w.0 == l.base)?].clone();
                q.min_price = l.price_from.or(q.min_price);
                q.max_price = l.price_to.or(q.max_price);
                Some((l, q))
            })
            .collect())
    }

    /// Read the next page of one request and store where it stands. Returns what passed the filters.
    async fn read_page(&self, s: &Search, load: &mut Load, q: &Query) -> Result<Vec<Listing>> {
        let now = chrono::Utc::now();
        let page = match self.olx.page(q, load.next, 50).await {
            Ok(p) => p,
            Err(e) => {
                load.attempts += 1;
                // a refusal will not pass in half a minute; a wrong request not at all
                let delay = match e.downcast_ref::<HttpError>().map(|h| h.status) {
                    Some(401 | 403 | 429) => (load.attempts <= 2).then_some(3600),
                    Some(400..=499) => None,
                    _ => retry_delay_secs(load.attempts),
                };
                load.retry_at = delay.map(|d| (now + chrono::Duration::seconds(d as i64)).to_rfc3339());
                load.status = if delay.is_some() { "waiting" } else { "failed" }.into();
                load.error = Some(e.to_string());
                self.store.save_load(s.id, load)?;
                tracing::warn!("search {} «{}» at {}: {e}", s.id, load.label, load.next);
                return Err(e);
            }
        };
        (load.attempts, load.retry_at, load.error) = (0, None, None);
        load.scanned += i64::from(page.read);
        load.total = page.total.map(|t| t as i64).or(load.total);
        let dates: Vec<_> = page.items.iter().filter(|l| !l.promoted).filter_map(filters::listed_at).collect();
        if let Some(d) = dates.iter().min() {
            let d = d.to_rfc3339();
            load.oldest = Some(load.oldest.take().map_or(d.clone(), |o| o.min(d)));
        }
        // newest first: once everything on a page is older than the period, so is the rest
        let past = filters::period_start(&s.filters, now).is_some_and(|start| !dates.is_empty() && dates.iter().all(|d| *d < start));
        load.status = match page.next {
            _ if past => "complete",
            Some(n) => {
                load.next = n;
                "open"
            }
            None if capped(&s.domain, load.total) || load.total.is_some_and(|t| load.scanned * 20 < t * 19) => "limited",
            None => "complete",
        }
        .into();
        // only a list the site stops counting can be read further in parts
        load.split = load.status == "limited" && !capped(&s.domain, load.total);
        Ok(filters::apply_client(page.items, &s.filters, &s.exclude, now))
    }

    /// The first page of every request. A failed one is tried again later by the background loading.
    pub(crate) async fn first_pages(&self, s: &Search) -> Result<(Vec<Listing>, Option<anyhow::Error>)> {
        let (mut out, mut error, mut read) = (vec![], None, 0);
        for (mut load, q) in self.load_plan(s).await? {
            match self.read_page(s, &mut load, &q).await {
                Ok(items) => {
                    read += 1;
                    load.matched += items.len() as i64;
                    self.store.save_load(s.id, &load)?;
                    out.push(items);
                }
                Err(e) => {
                    error.get_or_insert(e);
                }
            }
        }
        match error {
            Some(e) if read == 0 => Err(e),
            e => Ok((filters::merge_unique(out), e)),
        }
    }

    /// How many listings a search should gather without being asked.
    pub(crate) fn wanted(s: &Search) -> i64 {
        // statistics of a city need the city, not its newest ads
        if s.is_silent() || filters::period_start(&s.filters, chrono::Utc::now()).is_some() { PERIOD_LOAD } else { FIRST_LOAD }
    }

    /// One more page for this search, if one is wanted and due. `false` = nothing to do now.
    pub(crate) async fn load_step(&self, id: i64) -> Result<bool> {
        let Some(s) = self.store.search(id)? else { return Ok(false) };
        if s.seeded_at.is_none() || s.total_listings >= s.load_target {
            return Ok(false);
        }
        let plan = self.load_plan(&s).await?;
        let now = chrono::Utc::now();
        // the least read one first: no phrase or city starves another
        let Some((mut load, q)) = plan.iter().filter(|(l, _)| l.due(now)).min_by_key(|(l, _)| l.scanned).cloned() else {
            return self.split_limited(&s, &plan);
        };
        let Ok(mut items) = self.read_page(&s, &mut load, &q).await else {
            self.notify_changed();
            return Ok(true); // stored with its next try
        };
        let hidden = self.excluded_ids(&s.domain)?;
        items.retain(|l| !hidden.contains(&l.id));
        load.matched += self.store.add_loaded(id, &items, s.seeded_at.as_deref().filter(|_| s.active))? as i64;
        self.store.save_load(id, &load)?;
        self.notify_changed();
        Ok(true)
    }

    /// The site shows the first 1000 results only: read the rest in price ranges cut at the median of the known prices.
    fn split_limited(&self, s: &Search, plan: &[(Load, Query)]) -> Result<bool> {
        let Some((load, q)) = plan.iter().find(|(l, _)| l.status == "limited" && !l.split && capped(&s.domain, l.total)) else { return Ok(false) };
        let prices = self.store.known_prices(s.id, q.min_price, q.max_price)?;
        let cut = prices.get(prices.len() / 2).copied().filter(|m| prices.len() >= MIN_PRICES && prices[0] < *m && prices[prices.len() - 1] > *m);
        let ranges = plan.iter().filter(|(l, _)| l.base == load.base && l.is_range()).count();
        if let Some(cut) = cut.filter(|_| ranges + 2 <= MAX_RANGES) {
            for (from, to) in [(q.min_price, Some(cut)), (Some(cut), q.max_price)] {
                let text = |v: Option<f64>| v.map_or_else(|| "…".into(), |v| v.to_string());
                let whole = plan.iter().find(|(l, _)| l.qkey == load.base).map_or(load.label.as_str(), |(l, _)| l.label.as_str());
                let label = format!("{whole} · {} – {}", text(from), text(to)).trim_start_matches(" · ").to_string();
                let mut l = Load::new(format!("{}:{}-{}", load.base, text(from), text(to)), load.base.clone(), label);
                (l.price_from, l.price_to) = (from, to);
                self.store.save_load(s.id, &l)?;
            }
        }
        self.store.save_load(s.id, &Load { split: true, ..load.clone() })?;
        Ok(true)
    }

    /// Ask for `pages` more pages of listings. In the background when the application runs, at once without its loops.
    pub async fn load_more(self: &Arc<Self>, id: i64, pages: i64) -> Result<String> {
        let Some(s) = self.store.search(id)? else { anyhow::bail!("{}", crate::i18n::trf("поиск №{0} не найден", &[&id])) };
        if s.seeded_at.is_none() {
            anyhow::bail!("{}", crate::i18n::tr("Сначала выполните проверку поиска, затем можно загрузить ещё"));
        }
        self.store.retry_loads(id)?;
        self.store.set_load_target(id, (s.total_listings + pages.clamp(1, 20) * PAGE).max(s.load_target.min(PERIOD_LOAD)))?;
        self.notify_changed();
        if self.wake_loader() {
            return Ok(crate::i18n::tr("Загрузка продолжается в фоне"));
        }
        while self.load_step(id).await? {}
        let now = self.store.search(id)?.unwrap_or_default();
        let progress = self.store.load_progress(&now)?;
        let added = now.total_listings - s.total_listings;
        let mut message = if added > 0 { crate::i18n::trf("Загружено объявлений: {0}", &[&added]) } else { crate::i18n::tr("Новых объявлений не найдено") };
        if let Some(e) = progress.requests.iter().find_map(|l| l.error.as_ref()) {
            message = format!("{message}. {}", crate::i18n::trf("Загрузка остановлена ошибкой: {0}", &[&e]));
        }
        Ok(message)
    }

    /// One task per marketplace that has something to load: a slow site does not hold up the others.
    pub(crate) async fn loader_loop(self: Arc<Self>) {
        let busy = Arc::new(std::sync::Mutex::new(std::collections::HashSet::<String>::new()));
        loop {
            let list = self.store.searches().unwrap_or_else(|e| {
                tracing::error!("loader: {e}");
                vec![]
            });
            let mut work = std::collections::BTreeMap::<String, Vec<i64>>::new();
            for s in list.into_iter().filter(|s| s.seeded_at.is_some() && s.has_more && s.total_listings < s.load_target) {
                work.entry(s.domain).or_default().push(s.id);
            }
            for (domain, ids) in work {
                if !busy.lock().unwrap_or_else(|e| e.into_inner()).insert(domain.clone()) {
                    continue;
                }
                let (me, busy) = (self.clone(), busy.clone());
                tokio::spawn(async move {
                    // a page of each search in turn, until none of them has anything due
                    let mut ids = ids;
                    while !ids.is_empty() {
                        let mut left = vec![];
                        for id in ids {
                            match crate::retry::in_background(me.load_step(id)).await {
                                Ok(true) => left.push(id),
                                Ok(false) => {}
                                Err(e) => tracing::warn!("loading search {id}: {e}"),
                            }
                        }
                        ids = left;
                    }
                    busy.lock().unwrap_or_else(|e| e.into_inner()).remove(&domain);
                    me.notify_changed();
                });
            }
            let _ = tokio::time::timeout(Duration::from_secs(5), self.loader_wake.notified()).await;
        }
    }

    /// `false` when the background loop is not running.
    pub(crate) fn wake_loader(&self) -> bool {
        self.loader_wake.notify_one();
        self.loader_on.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(test)]
mod retry_tests {
    use super::*;

    #[test]
    fn retry_delays() {
        assert_eq!(retry_delay_secs(1), Some(30));
        assert_eq!(retry_delay_secs(2), Some(120));
        assert_eq!(retry_delay_secs(3), Some(600));
        assert_eq!(retry_delay_secs(4), Some(3600));
    }

    #[test]
    fn retry_out_of_range() {
        assert_eq!(retry_delay_secs(0), None);
        assert_eq!(retry_delay_secs(5), None);
        assert_eq!(retry_delay_secs(u32::MAX), None);
    }
}

#[cfg(test)]
mod live {
    use crate::core::{Core, SearchInput};
    use crate::filters::{CategoryRef, Filters};

    /// The complaint "three months are not loaded completely", on the real site.
    /// `cargo test --lib live_three_months -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "contacts live OLX"]
    async fn live_three_months() {
        let store = crate::store::Store::memory().unwrap();
        let core = Core::new(store, crate::olx::OlxClient::new(None, None).unwrap(), crate::telegram::Telegram::new(None).unwrap());
        for (query, category) in [("miniled, mini led", None), ("oled", None), ("iphone 13", Some(85))] {
            let filters = Filters { region_id: Some(8), published_within_h: Some(90 * 24), categories: category.map(|id| CategoryRef { id, name: "Телефоны".into() }).into_iter().collect(), ..Default::default() };
            let id = core.save_search(SearchInput { domain: "olx.kz".into(), query: query.into(), filters, ..Default::default() }).await.unwrap();
            core.run_search(id).await.unwrap();
            let mut steps = 0;
            while steps < 25 && core.load_step(id).await.unwrap() {
                steps += 1;
            }
            let p = core.store.load_progress(&core.store.search(id).unwrap().unwrap()).unwrap();
            eprintln!("«{query}»: {} | loaded {} | site says {:?}{} | read {} | back to {:?}", p.state, p.loaded, p.found, if p.found_is_minimum { "+" } else { "" }, p.scanned, p.oldest);
            for l in &p.requests {
                eprintln!("   {} | {} | read {} of {:?}, new {} | {:?}", l.label, l.status, l.scanned, l.total, l.matched, l.error);
            }
            assert!(p.loaded > 0);
        }
    }
}
