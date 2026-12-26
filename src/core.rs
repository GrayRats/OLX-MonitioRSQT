//! Engine: scheduler, per-bot Telegram pollers, delivery. UI-agnostic (GUI and --headless share it).
use anyhow::{anyhow, bail, Result};
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, Mutex};
use tokio::task::JoinHandle;

use crate::filters::{self, Filters};
use crate::notify::NotifySettings;
use crate::olx::profile::SourceKind;
use crate::olx::{valid_domain, Listing, OlxClient, Query, Sort};
use crate::store::{Cursors, Pending, Search, Store};
use crate::telegram::{bot_id_from_token, SendError, Telegram};

/// Listings gathered by the first run of a search.
pub const FIRST_LOAD: usize = 50;
/// Listings added by one "load more".
pub const MORE_STEP: usize = 50;
/// Upper bound of result pages requested by one first run or "load more" (a started round is finished).
pub const MAX_REQUESTS: usize = 12;
/// Ads whose own page is read during one poll (Kaspi Объявления).
const DETAILS_PER_POLL: usize = 8;

pub struct Core {
    pub ai: Arc<crate::ai::analyzer::Engine>,
    pub store: Arc<Store>,
    pub olx: OlxClient,
    pub tg: Telegram,
    changed: broadcast::Sender<()>,
    pollers: Mutex<HashMap<i64, (String, JoinHandle<()>)>>,
    running: Mutex<()>,
    /// One Telegram export per chat per minute.
    last_export: std::sync::Mutex<HashMap<i64, std::time::Instant>>,
    /// Searches being polled right now (shown as "проверяется…" in the GUI).
    checking: std::sync::Mutex<std::collections::BTreeSet<i64>>,
    /// Filter catalogues already read this run (the database copy is refreshed weekly).
    catalogs: std::sync::Mutex<HashMap<String, Arc<Vec<crate::olx::attrs::FilterDef>>>>,
    /// `domain:category` whose sub-categories were already requested this run (a leaf has none: do not ask again).
    expanded: std::sync::Mutex<std::collections::HashSet<String>>,
}

/// Where the database and profiles live (set once by the binary; shown in «О программе»).
pub static DATA_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Search as edited in the GUI (also used by the bot's /add).
#[derive(Debug, Clone, Deserialize, Default)]
pub struct SearchInput {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: String,
    pub domain: String,
    pub query: String,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
    #[serde(default)]
    pub city: String,
    pub distance: Option<i64>,
    #[serde(default)]
    pub sort: String,
    #[serde(default)]
    pub exclude: String,
    pub interval_s: Option<i64>,
    #[serde(default = "yes")]
    pub notify_drops: bool,
    pub target_id: Option<i64>,
    #[serde(default)]
    pub filters: Filters,
}
fn yes() -> bool {
    true
}

impl Core {
    pub fn new(store: Store, olx: OlxClient, tg: Telegram) -> Arc<Self> {
        // the interface language also decides the language of Telegram messages, also in --headless
        if let Some(l) = store.get_setting("ui.lang").ok().flatten() {
            crate::i18n::set_lang(&l);
        }
        let (changed, _) = broadcast::channel(16);
        let store = Arc::new(store);
        let tx = changed.clone();
        let tx_diag = changed.clone();
        crate::diag::install(store.clone(), move || {
            let _ = tx_diag.send(());
        });
        refresh_secrets(&store);
        let ai = crate::ai::analyzer::Engine::new(
            store.clone(),
            Arc::new(crate::ai::provider::build),
            Arc::new(move || {
                let _ = tx.send(());
            }),
        );
        Arc::new(Self { ai, store, olx, tg, changed, pollers: Mutex::new(HashMap::new()), running: Mutex::new(()), last_export: std::sync::Mutex::new(HashMap::new()), checking: std::sync::Mutex::new(Default::default()), catalogs: std::sync::Mutex::new(HashMap::new()), expanded: std::sync::Mutex::new(Default::default()) })
    }

    pub fn refresh_secrets(&self) {
        refresh_secrets(&self.store);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<()> {
        self.changed.subscribe()
    }
    pub fn notify_changed(&self) {
        let _ = self.changed.send(());
    }

    /// Spawn background loops on the current tokio runtime.
    pub fn start(self: &Arc<Self>) {
        // The analysis engine only talks to the user's own AI provider, so it runs in offline mode too.
        let ai = self.ai.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        ai.set_events(tx);
        tokio::spawn(async move { ai.run().await });
        let me = self.clone();
        tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                me.on_ai_event(ev).await;
            }
        });
        // Offline mode (tests, GUI scenarios, demos): never touch OLX or Telegram on our own.
        if std::env::var_os("OLX_RADAR_OFFLINE").is_some() {
            tracing::warn!("OLX_RADAR_OFFLINE is set: scheduler and bot pollers are disabled");
            return;
        }
        let me = self.clone();
        tokio::spawn(async move { me.scheduler_loop().await });
        let me = self.clone();
        tokio::spawn(async move { me.poller_supervisor().await });
    }

    // ---------------- scheduler ----------------
    async fn scheduler_loop(self: Arc<Self>) {
        loop {
            match self.store.searches() {
                Ok(list) => {
                    for s in list.into_iter().filter(|s| s.active && due(s)) {
                        let _ = self.run_search(s.id).await;
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
                Err(e) => tracing::error!("scheduler: {e}"),
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }

    /// One poll of one search. Serialised so manual "run now" never overlaps the scheduler.
    pub async fn run_search(&self, id: i64) -> Result<usize> {
        let _g = self.running.lock().await;
        let Some(s) = self.store.search(id)? else { bail!("{}", crate::i18n::trf("поиск №{0} не найден", &[&id])) };
        self.set_checking(id, true);
        let res = self.run_search_inner(&s).await;
        self.set_checking(id, false);
        self.store.mark_run(id, res.as_ref().err().map(|e| e.to_string()).as_deref())?;
        if let Err(e) = &res {
            tracing::warn!("search {} ({}): {e}", s.id, s.name);
        }
        self.notify_changed();
        res
    }

    /// Drop the condition filter from requests for categories that do not have one: the marketplace answers
    /// HTTP 400 ("filter_enum_state not applicable") instead of ignoring it. Without a catalogue nothing is dropped.
    async fn adapt_queries(&self, domain: &str, queries: &mut [crate::olx::Query]) {
        // Kaspi Объявления reads a category *page*: the path comes from the stored tree
        if self.olx.kind_of(domain) == crate::olx::profile::SourceKind::KaspiClassifieds {
            let tree = self.store.categories(domain, None).unwrap_or_default();
            for q in queries.iter_mut() {
                let chain = |id: i64| {
                    let (mut names, mut cur) = (vec![], tree.iter().find(|c| c.id == id));
                    while let Some(c) = cur {
                        names.push(c.name.clone());
                        cur = c.parent_id.and_then(|p| tree.iter().find(|x| x.id == p));
                    }
                    names.reverse();
                    names.join(" › ")
                };
                let found = q.category_id.and_then(|id| tree.iter().find(|c| c.id == id));
                q.category_path = found.map(|c| c.path.clone());
                q.category_label = found.map(|c| chain(c.id)).filter(|s| !s.is_empty());
            }
            return;
        }
        if queries.iter().all(|q| q.states.is_empty()) {
            return;
        }
        let Ok(defs) = self.filter_catalog(domain, false).await else { return };
        for q in queries.iter_mut() {
            if let Some(c) = q.category_id
                && let Ok(scope) = self.scope_with_subtree(domain, &[c]).await
                && !crate::olx::attrs::supports(&defs, crate::olx::attrs::STATE_KEY, &scope)
            {
                q.states.clear();
            }
        }
    }

    async fn run_search_inner(&self, s: &Search) -> Result<usize> {
        let mut queries = filters::build_queries(s)?;
        self.adapt_queries(&s.domain, &mut queries).await;
        let kind = self.olx.kind_of(&s.domain);
        let now = chrono::Utc::now();
        if s.seeded_at.is_none() {
            let sort = Sort::parse(&s.sort);
            // `seeded_at` must be the newest creation time: with another order the loaded listings do not show it,
            // and without it old ads would raise alerts
            let mut newest = vec![];
            if sort != Sort::Newest && kind != SourceKind::KaspiClassifieds {
                for q in &queries {
                    newest.extend(self.olx.page(q, 0, 50).await?.items);
                }
            }
            for q in &mut queries {
                q.sort = sort;
            }
            let mut cursors = vec![Some(0); queries.len()];
            let (items, error) = self.collect(s, &queries, &mut cursors, &mut HashSet::new(), FIRST_LOAD).await?;
            if let Some(e) = error {
                tracing::warn!("search {} ({}): first run incomplete: {e}", s.id, s.name);
                // what the failed request would have shown is unknown: nothing created before now may raise an alert
                newest.push(Listing { created: Some(now.to_rfc3339()), ..Default::default() });
            }
            self.store.seed_since(s.id, &items, &newest)?;
            self.store.set_cursors(s.id, &cursors)?;
            tracing::info!("search {} seeded with {} listings (silent)", s.id, items.len());
            return Ok(0);
        }
        let mut pages = vec![];
        let mut failed = None;
        for q in &queries {
            match self.olx.search(q, 0, 50).await {
                Ok(p) => pages.push(p),
                Err(e) => {
                    failed.get_or_insert(e);
                }
            }
        }
        if pages.is_empty()
            && let Some(e) = failed.take()
        {
            return Err(e);
        }
        let items = filters::apply_client(filters::merge_unique(pages), &s.filters, &s.exclude, now);
        let mut pending = self.store.diff(s, &items)?;
        if kind == SourceKind::KaspiClassifieds {
            self.add_details(s, &mut pending).await;
        }
        self.enqueue_ai(s, &pending);
        let sent = self.deliver(s, pending).await?;
        // what the other requests returned is handled; the failure is still shown on the search
        match failed {
            Some(e) => Err(e),
            None => Ok(sent),
        }
    }

    /// Read result pages in rounds (one page per request that has more) until `want` unknown listings are gathered.
    /// `cursors` move forward only for pages that were read; the second value is the error that stopped the reading
    /// after something had been done already.
    async fn collect(&self, s: &Search, queries: &[Query], cursors: &mut Cursors, known: &mut HashSet<i64>, want: usize) -> Result<(Vec<Listing>, Option<anyhow::Error>)> {
        let limit = (want / queries.len().max(1)).clamp(10, 50) as u32;
        let now = chrono::Utc::now();
        let (mut out, mut error, mut requests) = (vec![], None, 0);
        while cursors.iter().any(Option::is_some) {
            // the whole round, so that no city is starved by the ones before it
            for (q, cursor) in queries.iter().zip(cursors.iter_mut()) {
                let Some(offset) = *cursor else { continue };
                requests += 1;
                match self.olx.page(q, offset, limit).await {
                    Ok(page) => {
                        *cursor = page.next.filter(|n| *n > offset);
                        out.extend(filters::apply_client(page.items, &s.filters, &s.exclude, now).into_iter().filter(|l| known.insert(l.id)));
                    }
                    Err(e) if requests == 1 => return Err(e),
                    Err(e) => {
                        error.get_or_insert(e);
                    }
                }
            }
            if out.len() >= want || requests >= MAX_REQUESTS || error.is_some() {
                break;
            }
        }
        Ok((out, error))
    }

    /// Older results on request: stored silently (no Telegram messages, no AI jobs).
    pub async fn load_more(&self, id: i64) -> Result<String> {
        let _g = self.running.lock().await;
        let Some(s) = self.store.search(id)? else { bail!("{}", crate::i18n::trf("поиск №{0} не найден", &[&id])) };
        if s.seeded_at.is_none() {
            bail!("{}", crate::i18n::tr("Сначала выполните проверку поиска, затем можно загрузить ещё"));
        }
        self.set_checking(id, true);
        let res = self.load_more_inner(&s).await;
        self.set_checking(id, false);
        self.notify_changed();
        res
    }

    async fn load_more_inner(&self, s: &Search) -> Result<String> {
        let mut queries = filters::build_queries(s)?;
        self.adapt_queries(&s.domain, &mut queries).await;
        for q in &mut queries {
            q.sort = Sort::parse(&s.sort);
        }
        // a search saved by an older version has no positions: start over, what is here already is skipped
        let mut cursors = self.store.cursors(s.id)?.filter(|c| c.len() == queries.len()).unwrap_or_else(|| vec![Some(0); queries.len()]);
        let mut known = self.store.listing_ids(s.id)?;
        known.extend(self.excluded_ids(&s.domain)?);
        let (items, error) = self.collect(s, &queries, &mut cursors, &mut known, MORE_STEP).await?;
        let added = self.store.add_loaded(s.id, &items)?;
        self.store.set_cursors(s.id, &cursors)?;
        let mut message = if added > 0 {
            crate::i18n::trf("Загружено объявлений: {0}", &[&added])
        } else if cursors.iter().all(Option::is_none) {
            crate::i18n::tr("Больше объявлений нет")
        } else {
            crate::i18n::tr("На проверенных страницах подходящих объявлений нет, можно продолжить загрузку")
        };
        if let Some(e) = error {
            message = format!("{message}. {}", crate::i18n::trf("Загрузка остановлена ошибкой: {0}", &[&e]));
        }
        Ok(message)
    }

    /// Listings the user deleted on this marketplace.
    fn excluded_ids(&self, domain: &str) -> Result<Vec<i64>> {
        let c = self.store.c();
        let mut st = c.prepare("SELECT listing_id FROM listing_meta WHERE domain IS ?1 AND excluded=1")?;
        let v = st.query_map([domain], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }

    // ---------------- the ad's own page (Kaspi Объявления) ----------------
    async fn read_details(&self, domain: &str, listing_id: i64, url: &str) -> Result<()> {
        let details = self.olx.classifieds_ad(domain, url).await?;
        self.store.save_details(domain, listing_id, &details)
    }

    /// Fill new ads from their own pages before they are analysed and announced; a failure only means less detail.
    async fn add_details(&self, s: &Search, pending: &mut [Pending]) {
        let mut asked = 0;
        for p in pending {
            let id = p.listing.id;
            if asked < DETAILS_PER_POLL && p.old_price.is_none() && !p.reappeared && self.store.needs_details(&s.domain, id).unwrap_or(false) {
                asked += 1;
                if let Err(e) = self.read_details(&s.domain, id, &p.listing.url).await {
                    tracing::warn!("details of {} {id}: {e}", s.domain);
                }
            }
            // also what an earlier run has read: a retried message must not be poorer than the first attempt
            if let Err(e) = self.overlay_stored(s.id, &mut p.listing) {
                tracing::warn!("details of {} {id}: {e}", s.domain);
            }
        }
    }

    /// The stored fields an ad's own page fills, put over what the list page said.
    fn overlay_stored(&self, search_id: i64, l: &mut Listing) -> Result<()> {
        use rusqlite::OptionalExtension;
        type Stored = (Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);
        let row: Option<Stored> = self
            .store
            .c()
            .query_row("SELECT attrs,state,description,address,photos FROM listings WHERE search_id=?1 AND listing_id=?2 AND detailed=1", [search_id, l.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            .optional()?;
        let Some((attrs, state, description, address, photos)) = row else { return Ok(()) };
        if let Some(a) = attrs.and_then(|a| serde_json::from_str(&a).ok()) {
            l.attrs = a;
        }
        l.state = state.or(l.state.take());
        l.description = description.or(l.description.take());
        l.address = address.or(l.address.take());
        if let Some(p) = photos.and_then(|p| serde_json::from_str::<Vec<String>>(&p).ok()).filter(|p| !p.is_empty()) {
            l.photo = p.first().cloned();
            l.photos = p;
        }
        Ok(())
    }

    /// Read the own page of one stored listing (`domain:id`). `Ok(true)` when something was read.
    pub async fn enrich(&self, key: &str) -> Result<bool> {
        let Some((domain, id)) = key.rsplit_once(':').and_then(|(d, i)| Some((d, i.parse::<i64>().ok()?))) else { return Ok(false) };
        if std::env::var_os("OLX_RADAR_OFFLINE").is_some() || self.olx.kind_of(domain) != SourceKind::KaspiClassifieds || !self.store.needs_details(domain, id)? {
            return Ok(false);
        }
        let Some(row) = self.store.listing_row(domain, id)? else { return Ok(false) };
        self.read_details(domain, id, &row.url).await?;
        self.notify_changed();
        Ok(true)
    }

    fn set_checking(&self, id: i64, on: bool) {
        {
            let mut c = self.checking.lock().unwrap_or_else(|e| e.into_inner());
            if on { c.insert(id) } else { c.remove(&id) };
        }
        self.notify_changed();
    }

    /// New listings (and price drops, if enabled) go to the analysis queue. Never blocks or fails monitoring.
    fn enqueue_ai(&self, s: &Search, pending: &[Pending]) {
        let settings = crate::ai::AiSettings::load(&self.store);
        if !settings.enabled {
            return;
        }
        for p in pending {
            let reason = match p.old_price {
                None => "new",
                Some(_) if settings.analyze_on_price_drop => "price_drop",
                Some(_) => continue,
            };
            if let Err(e) = self.ai.enqueue(&s.domain, p.listing.id, reason) {
                tracing::warn!("ai enqueue: {e}");
            }
        }
    }

    async fn deliver(&self, s: &Search, pending: Vec<Pending>) -> Result<usize> {
        if pending.is_empty() {
            return Ok(0);
        }
        let Some(tid) = s.target_id else {
            crate::diag::report(crate::diag::Failure::kind(crate::diag::Category::Telegram, "Telegram", "deliver", "", "tg_no_chat", &s.name));
            bail!("{}", crate::i18n::trf("не выбран чат Telegram, ждут отправки уведомлений: {0}", &[&pending.len()])) };
        let Some(t) = self.store.target_by_id(tid)? else { bail!("{}", crate::i18n::tr("назначенный чат удалён")) };
        if !t.approved {
            crate::diag::report(crate::diag::Failure::kind(crate::diag::Category::Telegram, "Telegram", "deliver", "", "tg_not_approved", &t.chat_id.to_string()));
            bail!("{}", crate::i18n::trf("чат {0} ещё не подтверждён", &[&t.chat_id]));
        }
        let Some(token) = self.store.bot_token(t.bot_id)? else { bail!("{}", crate::i18n::tr("бот удалён")) };
        let notify = NotifySettings::load(&self.store);
        let ai_cfg = crate::ai::AiSettings::load(&self.store);
        let ai_available = ai_cfg.enabled && ai_cfg.is_ready();
        let images = crate::images::ImageSettings::load(&self.store);
        let mut sent = 0;
        // oldest first so the chat reads chronologically
        for p in pending.into_iter().rev() {
            if !notify.allows(&p) {
                // switched off in the settings: remember it as handled so it is not re-evaluated forever
                self.store.mark_delivered(s.id, &p)?;
                continue;
            }
            // optional pictures (IMG 1, IMG 2) go first, by URL; any problem only means "no pictures"
            if images.telegram {
                let urls = crate::images::pick(&p.listing.photos);
                if !urls.is_empty() {
                    match self.tg.send_photos(&token, t.chat_id, &urls).await {
                        Ok(()) => tokio::time::sleep(Duration::from_millis(1100)).await,
                        Err(e) => tracing::debug!("notification without images ({}): {e}", p.listing.id),
                    }
                }
            }
            let row = self.store.listing_row(&s.domain, p.listing.id)?;
            let ai = row.as_ref().and_then(|r| r.ai.clone());
            let kb = crate::notify::keyboard(&s.domain, p.listing.id, row.as_ref().is_some_and(|r| r.favorite), ai.is_some(), ai_available);
            match self.tg.send_with(&token, t.chat_id, &crate::notify::listing_message(s, &p, ai.as_ref()), Some(kb)).await {
                Ok(()) => {
                    self.store.mark_delivered(s.id, &p)?;
                    sent += 1;
                    tokio::time::sleep(Duration::from_millis(1100)).await;
                }
                Err(e) => bail!("{}", crate::i18n::trf("отправка в Telegram не удалась (успешно отправлено: {0}): {1}", &[&sent, &e])),
            }
        }
        Ok(sent)
    }

    // ---------------- Telegram output ----------------
    pub(crate) async fn send_out(&self, token: &str, chat_id: i64, out: crate::bot::Out) -> std::result::Result<(), SendError> {
        use crate::bot::Out;
        match out {
            Out::Text(t) => {
                for part in crate::notify::split_message(&t, 3800) {
                    self.tg.send(token, chat_id, &part).await?;
                }
                Ok(())
            }
            Out::Keyboard(t, k) => self.tg.send_with(token, chat_id, &t, Some(k)).await,
            Out::Document { name, bytes, caption } => self.tg.send_document(token, chat_id, &name, bytes, &caption).await,
            Out::Toast { id, text } => self.tg.answer_callback(token, &id, &text).await,
        }
    }

    /// Message to an approved chat; `None` when the chat is gone or not approved.
    async fn send_to_target(&self, target_id: i64, out: crate::bot::Out) {
        let Ok(Some(t)) = self.store.target_by_id(target_id) else { return };
        if !t.approved {
            return;
        }
        let Ok(Some(token)) = self.store.bot_token(t.bot_id) else { return };
        if let Err(e) = self.send_out(&token, t.chat_id, out).await {
            tracing::warn!("telegram: {e}");
        }
    }

    /// Chat that should receive a listing shared by hand: the one its search reports to, otherwise the
    /// only approved chat there is. `Err` explains why there is none.
    fn share_target(&self, row: &crate::listings::Row, approved: &[crate::store::Target]) -> Result<crate::store::Target> {
        let own = self.store.search(row.search_id)?.and_then(|s| s.target_id);
        if let Some(t) = own.and_then(|id| approved.iter().find(|t| t.id == id)) {
            return Ok(t.clone());
        }
        match approved {
            [only] => Ok(only.clone()),
            [] => bail!("{}", crate::i18n::tr("Нет подтверждённого Telegram-чата")),
            _ => bail!("{}", crate::i18n::tr("У поиска нет чата, а подтверждённых чатов несколько")),
        }
    }

    /// "Send to TG": every listing goes to its own search's chat; failures are reported per listing and
    /// never stop the rest. Messages are spaced out to stay inside Telegram's per-chat limit.
    pub async fn bulk_send_tg(&self, keys: &[String]) -> crate::bulk::Report {
        let (rows, mut rep) = crate::bulk::rows(&self.store, keys);
        let approved: Vec<_> = self.store.targets().unwrap_or_default().into_iter().filter(|t| t.approved).collect();
        let mut rep_ok = crate::bulk::Report::default();
        for (i, r) in rows.iter().enumerate() {
            let res = async {
                let t = self.share_target(r, &approved)?;
                let token = self.store.bot_token(t.bot_id)?.ok_or_else(|| anyhow!("{}", crate::i18n::tr("Бот не найден")))?;
                self.tg.send(&token, t.chat_id, &crate::notify::share_message(r)).await.map_err(|e| anyhow!("{e}"))
            }
            .await;
            rep_ok.push(&r.key(), res);
            if i + 1 < rows.len() {
                tokio::time::sleep(Duration::from_millis(1100)).await;
            }
        }
        // parse/lookup failures first, then the sending outcome
        rep.ok = rep_ok.ok;
        rep.failed.extend(rep_ok.failed);
        rep
    }

    /// Rate limit for Telegram exports: one per chat per minute.
    pub fn export_allowed(&self, target_id: i64) -> bool {
        let mut m = self.last_export.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
        if m.get(&target_id).is_some_and(|t| now.duration_since(*t) < Duration::from_secs(60)) {
            return false;
        }
        m.insert(target_id, now);
        true
    }

    /// Searches that belong to a chat (the only data that chat may read through the bot).
    pub fn own_search_ids(&self, target_id: i64) -> Vec<i64> {
        self.store.searches().unwrap_or_default().into_iter().filter(|s| s.target_id == Some(target_id)).map(|s| s.id).collect()
    }

    /// An analysis finished: answer whoever asked, or send an automatic follow-up for good/risky finds.
    async fn on_ai_event(&self, ev: crate::ai::analyzer::AiEvent) {
        use crate::ai::analyzer::Outcome;
        let Ok(Some(row)) = self.store.listing_row(&ev.job.domain, ev.job.listing_id) else { return };
        let Some(ai) = row.ai.clone() else { return };
        let ai_cfg = crate::ai::AiSettings::load(&self.store);
        let kb = crate::notify::keyboard(&row.domain, row.listing_id, row.favorite, true, ai_cfg.enabled && ai_cfg.is_ready());
        if let Some(tid) = ev.job.notify_target {
            let text = crate::notify::ai_report(&row, &format!("🤖 <b>{}</b>", crate::i18n::tr("AI-анализ по вашему запросу")));
            return self.send_to_target(tid, crate::bot::Out::Keyboard(text, kb)).await;
        }
        if !matches!(ev.outcome, Outcome::Analyzed(_)) || !matches!(ev.job.reason.as_str(), "new" | "price_drop") {
            return;
        }
        let Some(headline) = NotifySettings::load(&self.store).ai_followup(&ai) else { return };
        let Ok(Some(search)) = self.store.search(row.search_id) else { return };
        let Some(tid) = search.target_id else { return };
        self.send_to_target(tid, crate::bot::Out::Keyboard(crate::notify::ai_report(&row, &format!("<b>{headline}</b>")), kb)).await;
    }

    // ---------------- bot pollers ----------------
    async fn poller_supervisor(self: Arc<Self>) {
        loop {
            if let Ok(bots) = self.store.enabled_bots() {
                let mut map = self.pollers.lock().await;
                map.retain(|id, (tok, h)| {
                    let keep = bots.iter().any(|(i, t)| i == id && t == tok);
                    if !keep {
                        h.abort();
                    }
                    keep
                });
                for (id, token) in bots {
                    if let std::collections::hash_map::Entry::Vacant(slot) = map.entry(id) {
                        let me = self.clone();
                        let tok = token.clone();
                        slot.insert((token, tokio::spawn(async move { me.poll_bot(id, tok).await })));
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }

    async fn poll_bot(self: Arc<Self>, bot_id: i64, token: String) {
        // Skip the backlog: replaying old commands (e.g. /del) after a restart would be unsafe.
        let mut offset = match self.tg.get_updates(&token, -1, 0).await {
            Ok(u) => u.last().map(|u| u.update_id + 1).unwrap_or(0),
            Err(e) => {
                tracing::warn!("bot {bot_id}: {e}");
                0
            }
        };
        loop {
            match self.tg.get_updates(&token, offset, 25).await {
                Ok(updates) => {
                    for u in updates {
                        offset = offset.max(u.update_id + 1);
                        if u.chat_id == 0 {
                            // e.g. a button on an inline-mode message: just stop the spinner
                            if let Some((id, _)) = &u.callback {
                                let _ = self.tg.answer_callback(&token, id, &crate::i18n::tr("Недоступно")).await;
                            }
                            continue;
                        }
                        for out in crate::bot::handle(&self, bot_id, &u).await {
                            if let Err(e) = self.send_out(&token, u.chat_id, out).await {
                                tracing::warn!("bot {bot_id}: reply failed: {e}");
                            }
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("bot {bot_id}: getUpdates: {e}");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
        }
    }

    // ---------------- operations used by GUI and bot ----------------
    /// Add/refresh a bot by token. The numeric Bot ID is derived from the token and verified by getMe.
    pub async fn add_bot(&self, token: &str) -> Result<String> {
        let token = token.trim();
        let Some(id) = bot_id_from_token(token) else {
            bail!("{}", crate::i18n::tr("Нужен токен бота вида 123456:ABC-DEF: по одному ID сообщения отправить нельзя. Токен выдаёт @BotFather."))
        };
        let me = self.tg.get_me(token).await?;
        if me.id != id {
            bail!("{}", crate::i18n::tr("токен не соответствует ID бота"));
        }
        self.store.upsert_bot(me.id, &me.first_name, me.username.as_deref(), token)?;
        self.refresh_secrets();
        self.notify_changed();
        Ok(crate::i18n::trf("Бот @{0} (ID {1}) добавлен", &[&me.username.unwrap_or_default(), &me.id]))
    }

    pub async fn add_chat(&self, bot_id: i64, chat_id: i64) -> Result<i64> {
        let id = self.store.add_target(bot_id, chat_id, "", true)?;
        self.notify_changed();
        Ok(id)
    }

    pub async fn test_target(&self, target_id: i64) -> Result<()> {
        let t = self.store.target_by_id(target_id)?.ok_or_else(|| anyhow!("{}", crate::i18n::tr("чат не найден")))?;
        let token = self.store.bot_token(t.bot_id)?.ok_or_else(|| anyhow!("{}", crate::i18n::tr("бот не найден")))?;
        self.tg.send(&token, t.chat_id, &format!("✅ <b>OLX Radar</b>: {}", crate::i18n::tr("тестовое сообщение"))).await.map_err(|e: SendError| anyhow!("{e}"))
    }

    pub async fn save_search(&self, i: SearchInput) -> Result<i64> {
        let s = self.prepare_search(i).await?;
        let id = if s.id > 0 {
            self.store.update_search(&s)?;
            s.id
        } else {
            self.store.add_search(&s)?
        };
        self.notify_changed();
        Ok(id)
    }

    /// Check what was typed and turn it into a search (not stored yet).
    pub(crate) async fn prepare_search(&self, i: SearchInput) -> Result<Search> {
        if !valid_domain(&i.domain) {
            bail!("{}", crate::i18n::trf("{0} (доступны: {1})", &[&crate::olx::profile::domain_error(&i.domain), &crate::olx::domains().join(", ")]));
        }
        if !matches!(i.sort.as_str(), "" | "newest" | "price_asc" | "price_desc" | "relevance") {
            bail!("{}", crate::i18n::trf("Неизвестная сортировка «{0}»", &[&i.sort]));
        }
        let mut filters = i.filters.clone();
        let kind = self.olx.kind_of(&i.domain);
        if kind != SourceKind::Olx {
            // never store what a Kaspi source cannot apply
            filters.region_id = None;
            filters.region_name = None;
            filters.states.clear();
            filters.exchange = None;
        }
        if kind == SourceKind::KaspiShop {
            filters.seller = None;
            filters.published_within_h = None;
            filters.published_from = None;
            filters.published_to = None;
            filters.attrs.clear();
        }
        if !filters.cities.is_empty() || !i.city.trim().is_empty() {
            // a city is more precise than its region, and the requests carry only the city
            filters.region_id = None;
            filters.region_name = None;
        }
        if [i.min_price, i.max_price].iter().flatten().any(|p| !p.is_finite() || *p < 0.0) {
            bail!("{}", crate::i18n::tr("Цена не может быть отрицательной"));
        }
        if let (Some(min), Some(max)) = (i.min_price, i.max_price)
            && min > max
        {
            bail!("{}", crate::i18n::tr("Цена «от» больше цены «до»"));
        }
        filters::check_dates(&filters)?;
        // ids from another marketplace must never leak into this one
        for c in &filters.cities {
            let known = match kind {
                SourceKind::KaspiShop => crate::kaspi::cities::all().iter().any(|x| x.id == c.id),
                SourceKind::KaspiClassifieds => crate::kaspi::cities::classifieds_by_id(c.id).is_some(),
                SourceKind::Olx => self.store.city_known(&i.domain, c.id)? || self.store.city_in_use(&i.domain, c.id)?,
            };
            if !known {
                bail!("{}", crate::i18n::trf("город «{0}» ({1}) неизвестен для площадки {2}", &[&c.name, &c.id, &i.domain]));
            }
        }
        if kind == SourceKind::KaspiShop && !filters.categories.is_empty() {
            self.categories(&i.domain, false).await?; // the bundled list may have grown
        }
        if self.store.categories_loaded(&i.domain)? {
            for c in &filters.categories {
                if !self.store.category_known(&i.domain, c.id)? {
                    bail!("{}", crate::i18n::trf("категория «{0}» ({1}) неизвестна для площадки {2}", &[&c.name, &c.id, &i.domain]));
                }
            }
        }
        filters.states.retain(|s| s == "new" || s == "used");
        filters.attrs.retain(|a| !a.is_empty());
        self.validate_attrs(&i.domain, &filters).await?;
        let query = i.query.trim().to_string();
        if query.is_empty() {
            if kind != SourceKind::KaspiClassifieds {
                bail!("{}", crate::i18n::tr("пустой поисковый запрос"));
            }
            if filters.categories.is_empty() {
                bail!("{}", crate::i18n::tr("Укажите поисковый запрос или выберите категорию"));
            }
        }
        let (mut city_id, mut city_name) = (None, None);
        if !i.city.trim().is_empty() {
            match self.olx.lookup_city(&i.domain, i.city.trim()).await? {
                Some(c) => {
                    self.store.save_cities(&i.domain, std::slice::from_ref(&c))?;
                    city_id = Some(c.id);
                    city_name = Some(c.name);
                }
                None => bail!("{}", crate::i18n::trf("город «{0}» не найден на площадке {1}", &[&i.city, &i.domain])),
            }
        }
        // the Kaspi sources have no radius
        let distance = i.distance.filter(|d| *d > 0 && kind == SourceKind::Olx);
        if distance.is_some() && city_id.is_none() && filters.cities.is_empty() {
            bail!("{}", crate::i18n::tr("Радиус задан, а город не выбран: выберите город или очистите радиус"));
        }
        let name = match i.name.trim() {
            "" if query.is_empty() => filters.categories.first().map(|c| c.name.clone()).unwrap_or_default(),
            "" => query.clone(),
            n => n.to_string(),
        };
        Ok(Search {
            id: i.id,
            name,
            domain: i.domain,
            query,
            min_price: i.min_price,
            max_price: i.max_price,
            city_id,
            city_name,
            distance,
            sort: if i.sort.is_empty() { "newest".into() } else { i.sort },
            exclude: i.exclude,
            interval_s: i.interval_s.unwrap_or(300),
            notify_drops: i.notify_drops,
            active: true,
            target_id: i.target_id,
            filters,
            ..Default::default()
        })
    }

    /// One-off search with the same rules as a saved one; nothing is stored.
    pub(crate) async fn preview(&self, i: SearchInput, limit: usize) -> Result<Vec<Listing>> {
        let s = self.prepare_search(i).await?;
        let mut queries = filters::build_queries(&s)?;
        self.adapt_queries(&s.domain, &mut queries).await;
        let mut pages = vec![];
        for q in &queries {
            pages.push(self.olx.search(q, 0, limit as u32).await?);
        }
        let mut items = filters::apply_client(filters::merge_unique(pages), &s.filters, &s.exclude, chrono::Utc::now());
        items.truncate(limit);
        Ok(items)
    }

    // ---------------- reference data ----------------
    /// City suggestions: live lookup (cached for later), falling back to the local cache offline.
    pub async fn find_cities(&self, domain: &str, text: &str) -> Result<Vec<crate::olx::City>> {
        if !valid_domain(domain) {
            bail!("{}", crate::i18n::trf("площадка {0} не поддерживается", &[&domain]));
        }
        match self.olx.search_cities(domain, text).await {
            Ok(v) => {
                self.store.save_cities(domain, &v)?;
                Ok(rank_cities(v, text))
            }
            Err(e) => {
                let cached = self.store.find_cities(domain, text, 20)?;
                if cached.is_empty() { Err(e) } else { Ok(rank_cities(cached, text)) }
            }
        }
    }

    /// Category tree from the cache; crawled from OLX on first use or on `refresh`.
    pub async fn categories(&self, domain: &str, refresh: bool) -> Result<Vec<crate::olx::Category>> {
        if !valid_domain(domain) {
            bail!("{}", crate::i18n::trf("площадка {0} не поддерживается", &[&domain]));
        }
        // the Kaspi Shop list is bundled and can grow between versions
        if self.olx.kind_of(domain) == SourceKind::KaspiShop || refresh || !self.store.categories_loaded(domain)? {
            let tree = self.olx.fetch_categories(domain).await?;
            self.store.replace_categories(domain, &tree)?;
        }
        self.store.categories(domain, None)
    }

    /// Load the children of one category (deeper levels are fetched on demand) and merge them
    /// into the cached tree.
    pub async fn expand_category(&self, domain: &str, id: i64) -> Result<Vec<crate::olx::Category>> {
        if !valid_domain(domain) {
            bail!("{}", crate::i18n::trf("площадка {0} не поддерживается", &[&domain]));
        }
        if !self.store.category_known(domain, id)? {
            bail!("{}", crate::i18n::trf("категория {0} неизвестна для площадки {1}", &[&id, &domain]));
        }
        let fetched = self.olx.fetch_subtree(domain, id).await?;
        let merged = crate::olx::refs::merge_tree(self.store.categories(domain, None)?, fetched);
        self.store.replace_categories(domain, &merged)?;
        self.store.categories(domain, None)
    }

    /// The marketplace's filter catalogue: memory → database (fresh for a week) → the API.
    /// A failed refresh falls back to an older copy rather than losing the feature.
    /// Kaspi Объявления: only what was stored per category (see `classifieds_attributes`); Kaspi Shop has none.
    pub async fn filter_catalog(&self, domain: &str, refresh: bool) -> Result<Arc<Vec<crate::olx::attrs::FilterDef>>> {
        if !valid_domain(domain) {
            bail!("{}", crate::i18n::trf("площадка {0} не поддерживается", &[&domain]));
        }
        match self.olx.kind_of(domain) {
            SourceKind::KaspiClassifieds => return Ok(Arc::new(self.store.filter_catalog_load(domain)?.map(|c| c.1).unwrap_or_default())),
            SourceKind::KaspiShop => return Ok(Arc::default()),
            SourceKind::Olx => {}
        }
        if !refresh && let Some(c) = self.catalogs.lock().unwrap_or_else(|e| e.into_inner()).get(domain) {
            return Ok(c.clone());
        }
        let cached = self.store.filter_catalog_load(domain)?;
        // a copy saved before the condition filter was kept in it is refreshed at once
        let fresh = cached
            .as_ref()
            .is_some_and(|(at, d)| d.iter().any(|x| x.key == crate::olx::attrs::STATE_KEY) && chrono::DateTime::parse_from_rfc3339(at).is_ok_and(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_days() < 7));
        let defs = if fresh && !refresh {
            cached.map(|c| c.1).unwrap_or_default()
        } else {
            match self.olx.fetch_filter_catalog(domain).await {
                Ok(d) => {
                    self.store.filter_catalog_save(domain, &d)?;
                    d
                }
                Err(e) => match cached {
                    Some((_, d)) => {
                        tracing::warn!("filter catalogue of {domain} not refreshed: {e}");
                        d
                    }
                    None => return Err(e),
                },
            }
        };
        let arc = Arc::new(defs);
        self.catalogs.lock().unwrap_or_else(|e| e.into_inner()).insert(domain.to_string(), arc.clone());
        Ok(arc)
    }

    /// The categories (with everything below them) an attribute choice is valid for.
    fn attr_scope(&self, domain: &str, f: &Filters, a: &crate::olx::attrs::AttrFilter) -> Result<std::collections::HashSet<i64>> {
        let roots: Vec<i64> = match a.category_id {
            Some(c) => vec![c],
            None => f.categories.iter().map(|c| c.id).collect(),
        };
        self.store.category_scope(domain, &roots)
    }

    /// Reject attribute choices that the marketplace would refuse (HTTP 400) or silently turn into an empty result.
    async fn validate_attrs(&self, domain: &str, f: &Filters) -> Result<()> {
        if f.attrs.is_empty() {
            return Ok(());
        }
        let defs = self.filter_catalog(domain, false).await?;
        for a in &f.attrs {
            if let Some(c) = a.category_id
                && !f.categories.iter().any(|x| x.id == c)
            {
                bail!("{}", crate::i18n::tr("Характеристика привязана к категории, которой нет в поиске"));
            }
            // Kaspi Объявления: a filter belongs to exactly the category page it was read from
            let scope = if self.olx.kind_of(domain) == SourceKind::KaspiClassifieds {
                match (a.category_id, f.categories.as_slice()) {
                    (Some(c), _) => HashSet::from([c]),
                    (None, [one]) => HashSet::from([one.id]),
                    _ => bail!("{}", crate::i18n::tr("Характеристика привязана к категории, которой нет в поиске")),
                }
            } else {
                self.attr_scope(domain, f, a)?
            };
            if let Err(m) = crate::olx::attrs::validate(&defs, a, &scope) {
                bail!("{m}");
            }
        }
        Ok(())
    }

    /// The categories and everything below them. Sub-categories that are not in the cached tree yet are requested
    /// once per run (brand-like filters and the condition are defined on the leaves, so a parent needs its subtree).
    async fn scope_with_subtree(&self, domain: &str, ids: &[i64]) -> Result<std::collections::HashSet<i64>> {
        let scope = self.store.category_scope(domain, ids)?;
        if scope.len() > ids.len() || !self.store.categories_loaded(domain)? {
            return Ok(scope);
        }
        for id in ids {
            let first_time = self.expanded.lock().unwrap_or_else(|e| e.into_inner()).insert(format!("{domain}:{id}"));
            if first_time && self.store.category_known(domain, *id)? {
                let _ = self.expand_category(domain, *id).await;
            }
        }
        self.store.category_scope(domain, ids)
    }

    /// What the search dialog offers for the chosen categories: attribute definitions and whether the condition
    /// (new / used) applies to them at all.
    pub async fn search_options(&self, domain: &str, category_ids: &[i64], refresh: bool) -> Result<serde_json::Value> {
        let attrs = self.attributes_for(domain, category_ids, refresh).await?;
        if self.olx.kind_of(domain) == SourceKind::KaspiClassifieds {
            // the condition is one of the category's own filters there
            return Ok(json!({"attrs": attrs, "state": false}));
        }
        let defs = self.filter_catalog(domain, false).await?;
        let scope = self.scope_with_subtree(domain, category_ids).await?;
        // a parent category shows the condition when any of its sub-categories has it
        let state = category_ids.is_empty() || crate::olx::attrs::supports(&defs, crate::olx::attrs::STATE_KEY, &scope);
        Ok(json!({"attrs": attrs, "state": state}))
    }

    /// Attribute definitions for the chosen categories (what the search dialog offers), best first.
    /// If a category has no known sub-categories yet its subtree is loaded once, because brand-like filters
    /// are defined on the leaves.
    pub async fn attributes_for(&self, domain: &str, category_ids: &[i64], refresh: bool) -> Result<Vec<crate::olx::attrs::FilterDef>> {
        if self.olx.kind_of(domain) == SourceKind::KaspiClassifieds {
            return match category_ids {
                [id] => self.classifieds_attributes(domain, *id, refresh).await,
                _ => Ok(vec![]),
            };
        }
        let defs = self.filter_catalog(domain, refresh).await?;
        let scope = self.scope_with_subtree(domain, category_ids).await?;
        Ok(crate::olx::attrs::applicable(&defs, &scope).into_iter().cloned().collect())
    }

    /// The filters of one Kaspi Объявления category: the stored copy, otherwise read from the category's page
    /// (once per run) and merged into the stored catalogue.
    async fn classifieds_attributes(&self, domain: &str, id: i64, refresh: bool) -> Result<Vec<crate::olx::attrs::FilterDef>> {
        let stored: Vec<_> = self.filter_catalog(domain, false).await?.iter().filter(|d| d.categories == [id]).cloned().collect();
        if !refresh && !stored.is_empty() {
            return Ok(stored);
        }
        let key = format!("{domain}:filters:{id}");
        if !self.expanded.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone()) && !refresh {
            return Ok(stored);
        }
        let Some(path) = self.store.categories(domain, None)?.into_iter().find(|c| c.id == id).map(|c| c.path) else {
            self.expanded.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
            bail!("{}", crate::i18n::trf("категория {0} неизвестна для площадки {1}", &[&id, &domain]));
        };
        match self.olx.classifieds_filters(domain, id, &path).await {
            Ok(fresh) => {
                // held across load and save: two categories read at once must not overwrite each other
                let _guard = self.catalogs.lock().unwrap_or_else(|e| e.into_inner());
                let mut all = self.store.filter_catalog_load(domain)?.map(|c| c.1).unwrap_or_default();
                all.retain(|d| d.categories != [id]);
                all.extend(fresh.iter().cloned());
                self.store.filter_catalog_save(domain, &all)?;
                Ok(fresh)
            }
            Err(e) => {
                self.expanded.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
                if stored.is_empty() {
                    return Err(e);
                }
                tracing::warn!("filters of {domain} category {id} not refreshed: {e}");
                Ok(stored)
            }
        }
    }

    /// The category a person means by `text` (the bot's /add and /search).
    pub async fn find_category(&self, domain: &str, text: &str) -> Result<filters::CategoryRef> {
        let all = self.categories(domain, false).await?;
        let wanted = crate::text::fold(text.trim());
        let named = |c: &crate::olx::Category| filters::CategoryRef { id: c.id, name: c.name.clone() };
        if let Some(c) = all.iter().filter(|c| crate::text::fold(&c.name) == wanted).min_by_key(|c| c.depth) {
            return Ok(named(c));
        }
        let hits: Vec<_> = all.iter().filter(|c| !wanted.is_empty() && crate::text::fold(&c.name).contains(&wanted)).collect();
        match hits.as_slice() {
            [one] => Ok(named(one)),
            [] => bail!("{}", crate::i18n::trf("Категория «{0}» не найдена на площадке {1}", &[&text, &domain])),
            many => bail!("{}", crate::i18n::trf("Под «{0}» подходит несколько категорий, уточните: {1}", &[&text, &many.iter().take(5).map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")])),
        }
    }

    /// Settings, queue counters and recent jobs for the AI tab.
    pub fn ai_state(&self) -> serde_json::Value {
        let (queued, running, failed) = self.store.ai_queue_counts().unwrap_or_default();
        json!({
            "settings": crate::ai::AiSettings::load(&self.store),
            "queued": queued, "running": running, "failed": failed,
            "jobs": self.store.ai_jobs(50).unwrap_or_default(),
            "profile": crate::ai::setup::active_profile(&self.store),
        })
    }

    /// Manual analysis of selected listings (`domain:id` keys). Needs AI enabled and configured.
    pub fn analyze_keys(&self, keys: &[String]) -> Result<usize> {
        let s = crate::ai::AiSettings::load(&self.store);
        if !s.enabled {
            bail!("{}", crate::i18n::tr("AI выключен: включите его на вкладке «AI»"));
        }
        if !s.is_ready() {
            bail!("{}", crate::i18n::tr("AI не настроен: укажите провайдера, модель и адрес"));
        }
        let mut n = 0;
        for k in keys {
            let Some((domain, id)) = k.rsplit_once(':').and_then(|(d, i)| Some((d, i.parse::<i64>().ok()?))) else { continue };
            if self.ai.enqueue(domain, id, "manual")? {
                n += 1;
            }
        }
        self.notify_changed();
        Ok(n)
    }

    /// "Repeat" in the Diagnostics tab: run the cheapest real check for the category and report the outcome.
    pub async fn diag_retry(&self, category: &str) -> (bool, String) {
        self.refresh_secrets();
        if category == "telegram" {
            let bots = self.store.bots().unwrap_or_default();
            if bots.is_empty() {
                return (false, crate::i18n::tr("Боты не добавлены"));
            }
            let mut bad = vec![];
            for b in &bots {
                let Ok(Some(token)) = self.store.bot_token(b.id) else { continue };
                if let Err(e) = self.tg.get_me(&token).await {
                    bad.push(format!("{}: {e}", b.name));
                }
            }
            self.notify_changed();
            return if bad.is_empty() { (true, crate::i18n::trf("Боты отвечают: {0}", &[&bots.len()])) } else { (false, bad.join("; ")) };
        }
        let s = crate::ai::AiSettings::load(&self.store);
        if !s.is_ready() {
            return (false, crate::i18n::tr("AI не настроен: укажите провайдера, модель и адрес"));
        }
        let rep = crate::ai::setup::test_connection(&s).await;
        self.notify_changed();
        (rep.ok, rep.message)
    }

    /// One analysis of a built-in sample ad to check the connection and the answer format (stores nothing).
    pub async fn test_ai(&self) -> Result<String> {
        let s = crate::ai::AiSettings::load(&self.store);
        let provider = crate::ai::provider::build(&s)?;
        let listing = json!({"title": "Тестовое объявление: велосипед горный, 21 скорость", "price": 15000, "currency": "KZT", "condition": "used",
            "description": "Продаю горный велосипед, пользовался два сезона. Небольшие царапины на раме. Самовывоз.", "city": "Алматы"});
        let req = crate::ai::build_request(listing);
        let raw = tokio::time::timeout(std::time::Duration::from_secs(s.timeout_s + 15), provider.analyze(&req)).await.map_err(|_| anyhow!("{}", crate::i18n::tr("превышено время ожидания")))??;
        let a = crate::ai::scoring::validate(&raw, &provider.model(), &chrono::Utc::now().to_rfc3339())?;
        Ok(crate::i18n::trf("Подключение работает: оценка тестового объявления {0} — {1}", &[&a.score, &crate::verdict::Verdict::from_score(a.score).label()]))
    }

    /// Full UI state as JSON (never contains bot tokens).
    pub fn snapshot(&self) -> serde_json::Value {
        json!({
            "bots": self.store.bots().unwrap_or_default(),
            "targets": self.store.targets().unwrap_or_default(),
            "searches": self.store.searches().unwrap_or_default(),
            "domains": crate::olx::domains(),
            "ai": self.ai_state(),
            "checking": self.checking.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect::<Vec<_>>(),
            "notify": NotifySettings::load(&self.store),
            "images": crate::images::ImageSettings::load(&self.store),
        })
    }
}

/// Exact name matches first, then prefix matches; duplicates (same id) removed.
/// Tell the diagnostics which exact values are secret (bot tokens, the AI key) so they are masked everywhere.
pub fn refresh_secrets(store: &Store) {
    let mut v: Vec<String> = store.bots().unwrap_or_default().into_iter().filter_map(|b| store.bot_token(b.id).ok().flatten()).collect();
    v.extend(crate::ai::AiSettings::load(store).api_key());
    crate::diag::set_known_secrets(v);
}

pub fn rank_cities(mut v: Vec<crate::olx::City>, text: &str) -> Vec<crate::olx::City> {
    let t = text.trim().to_lowercase();
    let mut seen = std::collections::HashSet::new();
    v.retain(|c| seen.insert(c.id));
    // stable: within a rank OLX's own relevance order is preserved (big cities come first)
    v.sort_by_key(|c| {
        let n = c.name.to_lowercase();
        if n == t { 0 } else if n.starts_with(&t) { 1 } else { 2 }
    });
    v
}

fn due(s: &Search) -> bool {
    match s.last_run.as_deref().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()) {
        None => true,
        Some(t) => (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_seconds() >= s.interval_s,
    }
}

pub fn filter_excluded(items: Vec<Listing>, exclude: &str) -> Vec<Listing> {
    let words: Vec<String> = exclude.split(',').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return items;
    }
    items.into_iter().filter(|l| {
        let t = l.title.to_lowercase();
        !words.iter().any(|w| t.contains(w))
    }).collect()
}

pub fn format_message(s: &Search, p: &Pending) -> String {
    crate::notify::listing_message(s, p, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(id: i64, title: &str) -> Listing {
        Listing { id, title: title.into(), url: "https://x/?a=1&b=2".into(), price: Some(10.0), currency: Some("PLN".into()), city: Some("A<B".into()), created: None, photo: None, promoted: false, ..Default::default() }
    }

    #[test]
    fn city_suggestions_exact_first_and_deduped() {
        let c = |id, n: &str| crate::olx::City { id, name: n.into(), region_id: None, region: None, lat: None, lon: None, municipality: None };
        let r = rank_cities(vec![c(2, "Almaty district"), c(1, "Almaty"), c(2, "Almaty district"), c(3, "Alma")], "almaty");
        assert_eq!(r.iter().map(|x| x.id).collect::<Vec<_>>(), vec![1, 2, 3]);
        // same rank keeps the order OLX returned (not alphabetical)
        let r = rank_cities(vec![c(5, "Almalyk"), c(1, "Almaty"), c(2, "Almazny")], "alma");
        assert_eq!(r.iter().map(|x| x.id).collect::<Vec<_>>(), vec![5, 1, 2]);
    }

    #[test]
    fn exclude_words() {
        let v = filter_excluded(vec![listing(1, "iPhone 12"), listing(2, "Etui na iPhone")], "etui, case");
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn message_is_html_safe() {
        let s = Search { name: "n<>".into(), ..Default::default() };
        let m = format_message(&s, &Pending { listing: listing(1, "<b>x</b>"), old_price: None, reappeared: false });
        assert!(m.contains("&lt;b&gt;x&lt;/b&gt;") && m.contains("a=1&amp;b=2") && m.contains("A&lt;B"), "{m}");
    }

    #[tokio::test]
    async fn first_run_silent_second_run_notifies_and_failed_send_retries() {
        use wiremock::{matchers::{path, query_param}, Mock, MockServer, ResponseTemplate};
        let olx = MockServer::start().await;
        let tg = MockServer::start().await;
        let body = |ids: &[(i64, &str)]| {
            json!({"data": ids.iter().map(|(i, c)| json!({"id": i, "title": format!("t{i}"), "url": format!("https://x/{i}"), "created_time": c,
              "params": [{"key":"price","value":{"value": 10, "currency":"PLN"}}]})).collect::<Vec<_>>(), "metadata": {}})
        };
        // seeding call (offset 0, limit 50) returns 1 item and then empty page
        Mock::given(path("/api/v1/offers")).and(query_param("offset", "1")).respond_with(ResponseTemplate::new(200).set_body_json(body(&[]))).mount(&olx).await;
        Mock::given(path("/api/v1/offers")).and(query_param("offset", "0")).respond_with(ResponseTemplate::new(200).set_body_json(body(&[(1, "2020-01-01T00:00:00+00:00")]))).up_to_n_times(1).mount(&olx).await;
        let store = Store::memory().unwrap();
        store.upsert_bot(1, "b", None, "1:T").unwrap();
        let tid = store.add_target(1, 42, "c", true).unwrap();
        let core = Core::new(store, OlxClient::new(None, Some(olx.uri())).unwrap(), Telegram::new(Some(tg.uri())).unwrap());
        let sid = core.save_search_for_test(tid);
        assert_eq!(core.run_search(sid).await.unwrap(), 0); // seed: silent
        assert!(tg.received_requests().await.unwrap().is_empty());

        // new listing appears; Telegram fails first
        olx.reset().await;
        Mock::given(path("/api/v1/offers")).respond_with(ResponseTemplate::new(200).set_body_json(body(&[(2, "2999-01-01T00:00:00+00:00"), (1, "2020-01-01T00:00:00+00:00")]))).mount(&olx).await;
        Mock::given(path("/bot1:T/sendMessage")).respond_with(ResponseTemplate::new(500).set_body_json(json!({"ok":false,"error_code":500,"description":"boom"}))).up_to_n_times(1).mount(&tg).await;
        Mock::given(path("/bot1:T/sendMessage")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok":true,"result":{}}))).mount(&tg).await;
        assert!(core.run_search(sid).await.is_err());
        assert_eq!(core.run_search(sid).await.unwrap(), 1); // retried and delivered
        assert_eq!(core.run_search(sid).await.unwrap(), 0); // not duplicated
    }

    impl Core {
        fn save_search_for_test(&self, target: i64) -> i64 {
            self.store.add_search(&Search { name: "n".into(), domain: "olx.pl".into(), query: "q".into(), sort: "newest".into(), interval_s: 60, notify_drops: true, active: true, target_id: Some(target), ..Default::default() }).unwrap()
        }
    }

    #[tokio::test]
    async fn save_search_rejects_ids_from_another_marketplace() {
        let store = Store::memory().unwrap();
        store.save_cities("olx.pl", &[crate::olx::City { id: 5, name: "A".into(), region_id: None, region: None, lat: None, lon: None, municipality: None }]).unwrap();
        let core = Core::new(store, OlxClient::new(None, None).unwrap(), Telegram::new(None).unwrap());
        let mk = |domain: &str| SearchInput {
            domain: domain.into(),
            query: "q".into(),
            filters: Filters { cities: vec![filters::CityRef { id: 5, name: "A".into() }], ..Default::default() },
            ..Default::default()
        };
        assert!(core.save_search(mk("olx.pl")).await.is_ok());
        let e = core.save_search(mk("olx.kz")).await.unwrap_err().to_string();
        assert!(e.contains("неизвестен для площадки olx.kz"), "{e}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn kaspi_classifieds_search_drops_what_the_site_cannot_apply_and_reads_the_category_page() {
        use wiremock::matchers::{method, path};
        let srv = MockServer::start().await;
        Mock::given(method("GET")).and(path("/robots.txt")).respond_with(ResponseTemplate::new(200).set_body_string("User-agent: *\nDisallow: /api/\n")).mount(&srv).await;
        let page = r#"<script>window.__NUXT__=(function(){return {pinia:{search:{region:{key:"kz/alm/almaty"},query:"ноутбук",listing:{adverts:[{id:1,alias:"a",title:"Ноутбук",price:"78 000 ₸",region:"Алматы"},{id:2,title:"Ноутбук 2",price:"90 000 ₸"}]},category:{breadcrumbs:["elektronika","noutbuki"]}}}}}());</script>"#;
        Mock::given(method("GET")).and(path("/almaty/elektronika/noutbuki/k--%D0%BD%D0%BE%D1%83%D1%82%D0%B1%D1%83%D0%BA/")).respond_with(ResponseTemplate::new(200).set_body_string(page)).expect(1).mount(&srv).await;
        let store = Store::memory().unwrap();
        let c = |id, parent_id, name: &str, path: &str, depth| crate::olx::Category { id, parent_id, name: name.into(), path: path.into(), depth };
        store.replace_categories("obyavleniya.kaspi.kz", &[c(100_005, None, "Электроника", "/elektronika", 1), c(268, Some(100_005), "Ноутбуки", "/elektronika/noutbuki", 2)]).unwrap();
        let core = Core::new(store, OlxClient::new(None, Some(srv.uri())).unwrap(), Telegram::new(None).unwrap());
        let city = crate::kaspi::cities::classifieds_search("алматы")[0].id;
        let mk = |query: &str, cats: Vec<i64>| SearchInput {
            domain: "obyavleniya.kaspi.kz".into(),
            query: query.into(),
            filters: Filters {
                categories: cats.into_iter().map(|id| filters::CategoryRef { id, name: "Ноутбуки".into() }).collect(),
                cities: vec![filters::CityRef { id: city, name: "Алматы".into() }],
                states: vec!["new".into()],
                seller: Some("private".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        let e = core.save_search(mk(" ", vec![])).await.unwrap_err().to_string();
        assert!(e.contains("выберите категорию"), "{e}");
        assert!(core.save_search(mk("ноутбук", vec![])).await.is_ok(), "words alone are enough");
        let only_category = core.save_search(mk("", vec![268])).await.unwrap();
        assert_eq!(core.store.search(only_category).unwrap().unwrap().name, "Ноутбуки");
        let id = core.save_search(mk("ноутбук", vec![268])).await.unwrap();
        let s = core.store.search(id).unwrap().unwrap();
        assert!(s.filters.states.is_empty() && s.filters.cities.len() == 1 && s.filters.seller.is_some(), "what the site can apply is kept");
        core.run_search_inner(&s).await.unwrap();
        assert_eq!(core.store.recent_listings(id, 10).unwrap().len(), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn kaspi_shop_cities_come_from_the_bundled_list_and_select_the_catalogue_city() {
        use wiremock::matchers::{method, path, query_param};
        let srv = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/yml/product-view/pl/filters"))
            .and(query_param("c", "750000000"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"data":{"cards":[{"id":"7","title":"Ноутбук","unitPrice":1000,"shopLink":"/p/x-7/"}]}}"#))
            .expect(1..=3)
            .mount(&srv)
            .await;
        let core = Core::new(Store::memory().unwrap(), OlxClient::new(None, Some(srv.uri())).unwrap(), Telegram::new(None).unwrap());
        let found = core.find_cities("kaspi.kz", "алматы").await.unwrap();
        assert_eq!(found[0].id, 750000000, "{found:?}");
        let id = core
            .save_search(SearchInput {
                domain: "kaspi.kz".into(),
                query: "ноутбук".into(),
                distance: Some(30),
                filters: Filters { cities: vec![filters::CityRef { id: 750000000, name: "Алматы".into() }], region_id: Some(1), ..Default::default() },
                ..Default::default()
            })
            .await
            .unwrap();
        let s = core.store.search(id).unwrap().unwrap();
        assert_eq!((s.filters.cities.len(), s.filters.region_id, s.distance), (1, None, None), "the city stays, region and radius do not");
        core.run_search_inner(&s).await.unwrap();
        assert_eq!(core.store.recent_listings(id, 10).unwrap().len(), 1);
    }

    fn kz_catalog_body() -> String {
        std::fs::read_to_string(format!("{}/fixtures/olx.kz.filters.json", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }
    fn kz_tree() -> Vec<crate::olx::Category> {
        let c = |id, parent_id, name: &str, depth| crate::olx::Category { id, parent_id, name: name.into(), path: name.into(), depth };
        vec![c(37, None, "Электроника", 1), c(44, Some(37), "Телефоны", 2), c(85, Some(44), "Смартфоны", 3), c(108, None, "Легковые", 1), c(1107, Some(108), "Toyota", 2)]
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn attributes_are_offered_validated_cached_and_saved_with_the_search() {
        use wiremock::matchers::{method, path};
        let srv = MockServer::start().await;
        Mock::given(method("GET")).and(path("/api/v1/offers/metadata/filters/")).respond_with(ResponseTemplate::new(200).set_body_string(kz_catalog_body())).expect(1).mount(&srv).await;
        let store = Store::memory().unwrap();
        store.replace_categories("olx.kz", &kz_tree()).unwrap();
        let core = Core::new(store, OlxClient::new(None, Some(srv.uri())).unwrap(), Telegram::new(None).unwrap());
        // phones: the parent category offers the leaf's brand filter
        let defs = core.attributes_for("olx.kz", &[44], false).await.unwrap();
        assert!(defs.iter().any(|d| d.key == "filter_enum_mobile_phone_manufacturer") && !defs.iter().any(|d| d.key == "filter_float_motor_year"));
        // the catalogue is cached (the mock expects exactly one request)
        assert!(core.attributes_for("olx.kz", &[1107], false).await.unwrap().iter().any(|d| d.key == "filter_enum_model"));
        let mk = |attrs: Vec<crate::olx::attrs::AttrFilter>, cats: Vec<i64>| SearchInput {
            domain: "olx.kz".into(),
            query: "phone".into(),
            filters: Filters { categories: cats.into_iter().map(|id| filters::CategoryRef { id, name: id.to_string() }).collect(), attrs, ..Default::default() },
            ..Default::default()
        };
        let brand = |v: &str, cat| crate::olx::attrs::AttrFilter { key: "filter_enum_mobile_phone_manufacturer".into(), values: vec![v.into()], category_id: cat, ..Default::default() };
        let id = core.save_search(mk(vec![brand("2065", Some(44))], vec![44])).await.unwrap();
        assert_eq!(core.store.search(id).unwrap().unwrap().filters.attrs[0].values, ["2065"], "stored with the search and read back");
        // a brand that does not exist, a filter of another category, an empty choice
        assert!(core.save_search(mk(vec![brand("999999", Some(44))], vec![44])).await.is_err());
        let e = core.save_search(mk(vec![brand("2065", Some(1107))], vec![44, 1107])).await.unwrap_err().to_string();
        assert!(e.contains("не подходит"), "{e}");
        let id2 = core.save_search(mk(vec![brand("  ", None)], vec![44])).await.unwrap();
        assert!(core.store.search(id2).unwrap().unwrap().filters.attrs.is_empty(), "empty choices are dropped");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_condition_filter_is_dropped_where_the_marketplace_has_no_such_filter() {
        use wiremock::matchers::{method, path};
        let srv = MockServer::start().await;
        Mock::given(method("GET")).and(path("/api/v1/offers/metadata/filters/")).respond_with(ResponseTemplate::new(200).set_body_string(kz_catalog_body())).mount(&srv).await;
        let store = Store::memory().unwrap();
        let mut tree = kz_tree();
        let c = |id, parent_id, name: &str, depth| crate::olx::Category { id, parent_id, name: name.into(), path: name.into(), depth };
        tree.extend([c(38, Some(37), "Компьютеры", 2), c(1, None, "Недвижимость", 1), c(2982, Some(1), "Продажа квартир", 2)]);
        store.replace_categories("olx.kz", &tree).unwrap();
        let core = Core::new(store, OlxClient::new(None, Some(srv.uri())).unwrap(), Telegram::new(None).unwrap());
        let q = |cat: Option<i64>| crate::olx::Query { domain: "olx.kz".into(), category_id: cat, states: vec!["used".into()], ..Default::default() };
        let mut qs = vec![q(Some(38)), q(Some(1)), q(Some(2982)), q(None)];
        core.adapt_queries("olx.kz", &mut qs).await;
        let kept: Vec<bool> = qs.iter().map(|q| !q.states.is_empty()).collect();
        assert_eq!(kept, [true, false, false, true], "electronics keep the condition, real estate loses it (the site would answer HTTP 400), no category = unchanged");
        // what the search dialog is told
        assert_eq!(core.search_options("olx.kz", &[1], false).await.unwrap()["state"], false);
        assert_eq!(core.search_options("olx.kz", &[38], false).await.unwrap()["state"], true);
        assert_eq!(core.search_options("olx.kz", &[], false).await.unwrap()["state"], true);
    }

    // ---------------------------------------------------------------- Telegram delivery
    use crate::store::Search as S;
    use serde_json::Value;
    use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};

    struct Env {
        core: Arc<Core>,
        tg: MockServer,
        search: S,
    }
    async fn env() -> Env {
        let tg = MockServer::start().await;
        Mock::given(path("/bot1:T/sendMessage")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true, "result": {}}))).mount(&tg).await;
        let store = Store::memory().unwrap();
        store.upsert_bot(1, "b", None, "1:T").unwrap();
        let tid = store.add_target(1, 42, "chat", true).unwrap();
        let sid = store.add_search(&S { name: "rower".into(), domain: "olx.pl".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, notify_drops: true, active: true, target_id: Some(tid), ..Default::default() }).unwrap();
        for id in [1, 2] {
            store
                .c()
                .execute("INSERT INTO listings(search_id,listing_id,title,url,price,currency,price_local,first_seen,notified,domain) VALUES(?1,?2,'t','https://x/1',10,'PLN',10,'2026-12-01T00:00:00Z',0,'olx.pl')", rusqlite::params![sid, id])
                .unwrap();
        }
        let search = store.search(sid).unwrap().unwrap();
        let core = Core::new(store, OlxClient::new(None, None).unwrap(), Telegram::new(Some(tg.uri())).unwrap());
        Env { core, tg, search }
    }
    fn pending(id: i64, old: Option<f64>, re: bool) -> Pending {
        Pending { listing: Listing { id, title: format!("Rower {id}"), url: "https://x/1".into(), price: Some(10.0), currency: Some("PLN".into()), ..Default::default() }, old_price: old, reappeared: re }
    }
    async fn bodies(e: &Env) -> Vec<Value> {
        e.tg.received_requests().await.unwrap().iter().filter(|r| r.url.path().ends_with("sendMessage")).map(|r| serde_json::from_slice(&r.body).unwrap()).collect()
    }
    fn ai_row(core: &Core, id: i64, score: i64, cost: &str) {
        core.store
            .c()
            .execute(
                "INSERT OR REPLACE INTO ai_analysis(domain,listing_id,score,verdict,summary,pros,risks,hidden_costs,cost_level,confidence,analyzed_at,model) VALUES('olx.pl',?1,?2,'x','Кратко','[\"Цена\"]','[\"Риск\"]','[]',?3,0.8,'2026-12-05T00:00:00Z','m')",
                rusqlite::params![id, score, cost],
            )
            .unwrap();
    }

    #[tokio::test]
    async fn notification_carries_buttons_and_the_ai_block_when_an_analysis_exists() {
        let e = env().await;
        ai_row(&e.core, 1, 92, "low");
        e.core.deliver(&e.search, vec![pending(1, None, false), pending(2, Some(20.0), false)]).await.unwrap();
        let b = bodies(&e).await;
        assert_eq!(b.len(), 2);
        // oldest first: listing 2 (a price drop, no analysis), then listing 1 (new, analysed)
        assert!(b[0]["text"].as_str().unwrap().contains("📉") && !b[0]["text"].as_str().unwrap().contains("🤖"));
        let t = b[1]["text"].as_str().unwrap();
        assert!(t.contains("<b>92/100</b>") && t.contains("pl:1"), "{t}");
        assert_eq!(b[1]["reply_markup"]["inline_keyboard"][0][0]["callback_data"], "fav:olx.pl:1");
        assert_eq!(b[1]["reply_markup"]["inline_keyboard"][0].as_array().unwrap().len(), 1, "no AI button while AI is off");
    }

    #[tokio::test]
    async fn disabled_event_types_are_skipped_but_remembered() {
        let e = env().await;
        crate::notify::NotifySettings { new_listing: false, price_drop: true, ..Default::default() }.save(&e.core.store).unwrap();
        e.core.deliver(&e.search, vec![pending(1, None, false), pending(2, None, true)]).await.unwrap();
        let t: Vec<String> = bodies(&e).await.iter().map(|b| b["text"].as_str().unwrap().to_string()).collect();
        assert_eq!(t.len(), 1, "only the comeback goes out: {t:?}");
        assert!(t[0].contains("Снова в выдаче"));
        let n: i64 = e.core.store.c().query_row("SELECT COUNT(*) FROM listings WHERE notified=1", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2, "the muted one is marked handled, not retried forever");
    }

    #[tokio::test]
    async fn ai_followups_go_to_the_searchs_chat_only_for_good_or_risky_finds() {
        use crate::ai::{analyzer::{AiEvent, Outcome}, queue::Job};
        let e = env().await;
        let job = |id, reason: &str, notify| Job { id: 0, domain: "olx.pl".into(), listing_id: id, status: "running".into(), reason: reason.into(), attempts: 1, error: None, title: None, notify_target: notify };
        ai_row(&e.core, 1, 90, "low");
        ai_row(&e.core, 2, 55, "low");
        e.core.on_ai_event(AiEvent { job: job(1, "new", None), outcome: Outcome::Analyzed(90) }).await;
        e.core.on_ai_event(AiEvent { job: job(2, "new", None), outcome: Outcome::Analyzed(55) }).await;
        e.core.on_ai_event(AiEvent { job: job(1, "new", None), outcome: Outcome::Cached }).await;
        let b = bodies(&e).await;
        assert_eq!(b.len(), 1, "only the good fresh analysis: {b:?}");
        assert!(b[0]["text"].as_str().unwrap().contains("🔥"));
        assert_eq!(b[0]["chat_id"], 42);
        // risky: very low score
        ai_row(&e.core, 2, 12, "low");
        e.core.on_ai_event(AiEvent { job: job(2, "price_drop", None), outcome: Outcome::Analyzed(12) }).await;
        assert!(bodies(&e).await[1]["text"].as_str().unwrap().contains("высокий риск"));
        // an explicit request is always answered, to the asker
        e.core.on_ai_event(AiEvent { job: job(2, "manual", Some(1)), outcome: Outcome::Analyzed(12) }).await;
        let b = bodies(&e).await;
        assert_eq!(b.len(), 3);
        assert!(b[2]["text"].as_str().unwrap().contains("по вашему запросу"));
    }

    // ---------------------------------------------------------------- optional images in notifications
    fn with_photos(mut p: Pending, urls: &[&str]) -> Pending {
        p.listing.photos = urls.iter().map(|u| u.to_string()).collect();
        p
    }
    async fn calls(e: &Env) -> Vec<String> {
        e.tg.received_requests().await.unwrap().iter().map(|r| r.url.path().rsplit('/').next().unwrap().to_string()).collect()
    }
    const IMG1: &str = "https://frankfurt.apollo.olxcdn.com:443/v1/files/aaa-KZ/image;s=800x600";
    const IMG2: &str = "https://frankfurt.apollo.olxcdn.com:443/v1/files/bbb-KZ/image;s=800x600";

    #[tokio::test]
    async fn images_are_off_for_telegram_by_default() {
        let e = env().await;
        e.core.deliver(&e.search, vec![with_photos(pending(1, None, false), &[IMG1, IMG2])]).await.unwrap();
        assert_eq!(calls(&e).await, ["sendMessage"], "no photo request unless the user switched the option on");
    }

    #[tokio::test]
    async fn two_images_precede_the_text_and_never_replace_it() {
        let e = env().await;
        Mock::given(path("/bot1:T/sendMediaGroup")).respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true, "result": []}))).mount(&e.tg).await;
        crate::images::ImageSettings { card: true, telegram: true }.save(&e.core.store).unwrap();
        e.core.deliver(&e.search, vec![with_photos(pending(1, None, false), &[IMG1, IMG2, "https://x.example.com/third.jpg"])]).await.unwrap();
        assert_eq!(calls(&e).await, ["sendMediaGroup", "sendMessage"]);
        let reqs = e.tg.received_requests().await.unwrap();
        let album: Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!(album["media"].as_array().unwrap().len(), 2, "IMG 1 and IMG 2 only");
        assert_eq!(album["media"][0]["media"], "https://frankfurt.apollo.olxcdn.com/v1/files/aaa-KZ/image;s=800x600", "normalised URL, no :443");
        let text: Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert!(text["text"].as_str().unwrap().contains("Rower 1") && text["reply_markup"].is_object(), "the notification itself is unchanged");
    }

    #[tokio::test]
    async fn telegram_refusing_the_pictures_does_not_lose_the_notification() {
        let e = env().await;
        let refuse = ResponseTemplate::new(400).set_body_json(json!({"ok": false, "error_code": 400, "description": "Bad Request: failed to get HTTP URL content"}));
        Mock::given(path_regex_photo()).respond_with(refuse).mount(&e.tg).await;
        crate::images::ImageSettings { card: true, telegram: true }.save(&e.core.store).unwrap();
        let sent = e.core.deliver(&e.search, vec![with_photos(pending(1, None, false), &[IMG1, IMG2])]).await.unwrap();
        assert_eq!(sent, 1, "text delivered");
        assert_eq!(calls(&e).await.last().map(String::as_str), Some("sendMessage"));
        let n: i64 = e.core.store.c().query_row("SELECT COUNT(*) FROM listings WHERE listing_id=1 AND notified=1", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "and remembered as delivered");
    }

    #[tokio::test]
    async fn unusable_urls_are_never_sent_to_telegram() {
        let e = env().await;
        crate::images::ImageSettings { card: true, telegram: true }.save(&e.core.store).unwrap();
        e.core.deliver(&e.search, vec![with_photos(pending(1, None, false), &["file:///etc/passwd", "http://127.0.0.1/a.jpg", "javascript:alert(1)"])]).await.unwrap();
        assert_eq!(calls(&e).await, ["sendMessage"], "nothing usable → plain notification");
    }

    #[tokio::test]
    async fn bulk_send_goes_to_the_searchs_chat_and_reports_each_failure() {
        let e = env().await;
        ai_row(&e.core, 1, 92, "low");
        let rep = e.core.bulk_send_tg(&["olx.pl:1".into(), "olx.pl:2".into(), "olx.pl:99".into(), "junk".into()]).await;
        assert_eq!((rep.ok.len(), rep.failed.len()), (2, 2), "{rep:?}");
        let b = bodies(&e).await;
        assert_eq!(b.len(), 2);
        assert!(b.iter().all(|m| m["chat_id"] == 42));
        assert!(b[0]["text"].as_str().unwrap().contains("92/100") && b[0]["text"].as_str().unwrap().contains("pl:1"));
        // a chat that is not approved receives nothing
        let tid = e.core.store.targets().unwrap()[0].id;
        e.core.store.approve_target(tid, false).unwrap();
        let rep = e.core.bulk_send_tg(&["olx.pl:1".into()]).await;
        assert_eq!((rep.ok.len(), rep.failed.len()), (0, 1));
        assert_eq!(bodies(&e).await.len(), 2, "nothing more was sent");
    }

    fn path_regex_photo() -> wiremock::matchers::PathRegexMatcher {
        wiremock::matchers::path_regex(r"/bot1:T/(sendPhoto|sendMediaGroup)")
    }
}

#[cfg(test)]
mod paging_tests {
    use super::*;
    use wiremock::{
        matchers::{method, path, path_regex, query_param},
        Mock, MockServer, Request, ResponseTemplate,
    };

    const OLD: &str = "2020-01-01T00:00:00+00:00";
    const NEW: &str = "2999-01-01T00:00:00+00:00";
    const KL: &str = "obyavleniya.kaspi.kz";

    fn param(r: &Request, name: &str) -> Option<i64> {
        r.url.query_pairs().find(|(k, _)| k == name).and_then(|(_, v)| v.parse().ok())
    }
    fn offers(ids: impl Iterator<Item = i64>, created: &str) -> ResponseTemplate {
        let data: Vec<_> = ids.map(|i| json!({"id": i, "title": format!("t{i}"), "url": format!("https://x/{i}"), "created_time": created})).collect();
        ResponseTemplate::new(200).set_body_json(json!({"data": data, "metadata": {}}))
    }
    /// `total` offers per city; the ids of a city start at `city_id * 1000`.
    fn catalogue(total: i64) -> impl Fn(&Request) -> ResponseTemplate {
        move |r| {
            let (offset, limit) = (param(r, "offset").unwrap(), param(r, "limit").unwrap());
            let base = param(r, "city_id").unwrap_or(0) * 1000;
            offers((offset..total.min(offset + limit)).map(move |i| base + i + 1), OLD)
        }
    }
    fn city(id: i64) -> crate::olx::City {
        crate::olx::City { id, name: format!("c{id}"), region_id: None, region: None, lat: None, lon: None, municipality: None }
    }
    async fn core_for(srv: &MockServer) -> Arc<Core> {
        let store = Store::memory().unwrap();
        store.save_cities("olx.pl", &[city(1), city(2), city(3)]).unwrap();
        Core::new(store, OlxClient::new(None, Some(srv.uri())).unwrap(), Telegram::new(None).unwrap())
    }
    fn input(cities: &[i64]) -> SearchInput {
        SearchInput {
            domain: "olx.pl".into(),
            query: "q".into(),
            filters: Filters { cities: cities.iter().map(|id| filters::CityRef { id: *id, name: format!("c{id}") }).collect(), ..Default::default() },
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn first_run_stops_at_fifty_and_load_more_continues_to_the_end_without_duplicates() {
        let srv = MockServer::start().await;
        Mock::given(path("/api/v1/offers")).respond_with(catalogue(120)).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(input(&[])).await.unwrap();
        let e = core.load_more(id).await.unwrap_err().to_string();
        assert!(e.contains("Сначала выполните"), "{e}");
        core.run_search(id).await.unwrap();
        assert_eq!(core.store.search(id).unwrap().unwrap().total_listings, FIRST_LOAD as i64);
        assert_eq!(core.store.cursors(id).unwrap(), Some(vec![Some(50)]));
        assert_eq!(srv.received_requests().await.unwrap().len(), 1);
        assert!(core.load_more(id).await.unwrap().contains("50"));
        assert!(core.load_more(id).await.unwrap().contains("20"));
        let s = core.store.search(id).unwrap().unwrap();
        assert_eq!((s.total_listings, s.has_more), (120, false));
        assert_eq!(core.load_more(id).await.unwrap(), "Больше объявлений нет");
        assert!(core.store.ai_jobs(10).unwrap().is_empty());
    }

    #[tokio::test]
    async fn every_city_gets_its_page_and_a_search_saved_before_paging_starts_over() {
        let srv = MockServer::start().await;
        Mock::given(path("/api/v1/offers")).respond_with(catalogue(40)).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(input(&[1, 2, 3])).await.unwrap();
        core.run_search(id).await.unwrap();
        let ids = core.store.listing_ids(id).unwrap();
        assert!([1, 2, 3].iter().all(|c| ids.contains(&(c * 1000 + 1))), "no city starves another: {ids:?}");
        // 16 per request: 48 after one round is not enough yet, so all three are asked again
        assert_eq!(core.store.cursors(id).unwrap(), Some(vec![Some(32); 3]));
        // as saved by an older version: no positions at all
        core.store.c().execute("UPDATE searches SET paging=NULL", []).unwrap();
        assert!(core.store.search(id).unwrap().unwrap().has_more);
        let message = core.load_more(id).await.unwrap();
        assert!(message.contains("Загружено объявлений"), "{message}");
        let s = core.store.search(id).unwrap().unwrap();
        assert_eq!(s.total_listings as usize, core.store.listing_ids(id).unwrap().len());
        assert_eq!(s.total_listings, 120, "the eight older ones of every city were added");
    }

    #[tokio::test]
    async fn an_error_in_the_middle_keeps_what_was_read_and_the_failed_position() {
        let srv = MockServer::start().await;
        let good = catalogue(200);
        Mock::given(path("/api/v1/offers")).and(query_param("city_id", "2")).respond_with(ResponseTemplate::new(400)).mount(&srv).await;
        Mock::given(path("/api/v1/offers")).respond_with(good).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(input(&[1, 2, 3])).await.unwrap();
        core.run_search(id).await.unwrap(); // partial first run is kept
        assert_eq!(core.store.search(id).unwrap().unwrap().total_listings, 32);
        assert_eq!(core.store.cursors(id).unwrap(), Some(vec![Some(16), Some(0), Some(16)]));
        let message = core.load_more(id).await.unwrap();
        assert!(message.contains("Загружено объявлений: 32") && message.contains("Загрузка остановлена ошибкой"), "{message}");
        assert_eq!(core.store.cursors(id).unwrap(), Some(vec![Some(32), Some(0), Some(32)]));
        // the first request of all failing with nothing read is an error
        let first = core.save_search(input(&[2])).await.unwrap();
        assert!(core.run_search(first).await.is_err());
        assert!(core.store.search(first).unwrap().unwrap().seeded_at.is_none());
    }

    #[tokio::test]
    async fn a_failing_request_of_a_poll_does_not_hide_what_the_others_found() {
        let srv = MockServer::start().await;
        Mock::given(path("/api/v1/offers")).respond_with(catalogue(1)).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(input(&[1, 2])).await.unwrap();
        core.run_search(id).await.unwrap();
        srv.reset().await;
        Mock::given(path("/api/v1/offers")).and(query_param("city_id", "1")).respond_with(ResponseTemplate::new(400)).mount(&srv).await;
        Mock::given(path("/api/v1/offers")).respond_with(offers(5..6, NEW)).mount(&srv).await;
        // no chat: delivering fails, which shows that the found listing reached the delivery
        let e = core.run_search(id).await.unwrap_err().to_string();
        assert!(e.contains("не выбран чат"), "{e}");
        assert!(core.store.listing_ids(id).unwrap().contains(&5));
        // nothing to deliver: the request's own error is reported
        core.store.mark_notified(id, 5).unwrap();
        let e = core.run_search(id).await.unwrap_err().to_string();
        assert!(e.contains("400"), "{e}");
    }

    #[tokio::test]
    async fn another_sort_order_still_gets_the_newest_creation_time_as_baseline() {
        let srv = MockServer::start().await;
        Mock::given(path("/api/v1/offers")).and(query_param("sort_by", "created_at:desc")).respond_with(offers(1..2, "2025-05-05T00:00:00+00:00")).expect(1).mount(&srv).await;
        Mock::given(path("/api/v1/offers")).and(query_param("sort_by", "filter_float_price:asc")).and(query_param("offset", "0")).respond_with(offers(2..3, OLD)).mount(&srv).await;
        Mock::given(path("/api/v1/offers")).respond_with(offers(0..0, OLD)).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(SearchInput { sort: "price_asc".into(), ..input(&[]) }).await.unwrap();
        core.run_search(id).await.unwrap();
        let s = core.store.search(id).unwrap().unwrap();
        assert!(s.seeded_at.unwrap().starts_with("2025-05-05"));
        assert_eq!(core.store.listing_ids(id).unwrap(), HashSet::from([2]), "the newest page only sets the baseline");
    }

    #[tokio::test]
    async fn radius_region_price_and_sort_are_not_silently_lost() {
        let srv = MockServer::start().await;
        let core = core_for(&srv).await;
        let mut i = input(&[1]);
        i.distance = Some(30);
        i.filters.region_id = Some(7);
        let s = core.prepare_search(i).await.unwrap();
        assert_eq!((s.distance, s.filters.region_id), (Some(30), None));
        assert_eq!(filters::build_queries(&s).unwrap()[0].distance, Some(30));
        let error = |i: SearchInput| {
            let core = core.clone();
            async move { core.save_search(i).await.unwrap_err().to_string() }
        };
        assert!(error(SearchInput { distance: Some(30), ..input(&[]) }).await.contains("город не выбран"));
        assert!(error(SearchInput { min_price: Some(-1.0), ..input(&[]) }).await.contains("отрицательной"));
        assert!(error(SearchInput { min_price: Some(9.0), max_price: Some(1.0), ..input(&[]) }).await.contains("больше цены"));
        assert!(error(SearchInput { sort: "cheap".into(), ..input(&[]) }).await.contains("cheap"));
        assert!(error(SearchInput { filters: Filters { published_from: Some("x".into()), ..Default::default() }, ..input(&[]) }).await.contains("дату публикации"));
        assert!(error(SearchInput { query: " ".into(), ..input(&[]) }).await.contains("пустой"));
    }

    #[tokio::test]
    async fn kaspi_shop_stores_only_what_it_applies_and_rewrites_the_bundled_categories() {
        let srv = MockServer::start().await;
        let core = core_for(&srv).await;
        // a list saved by an older version
        core.store.replace_categories("kaspi.kz", &crate::kaspi::shop::categories()[..2]).unwrap();
        let last = crate::kaspi::shop::categories().pop().unwrap();
        let s = core
            .prepare_search(SearchInput {
                domain: "kaspi.kz".into(),
                query: "q".into(),
                filters: Filters { categories: vec![filters::CategoryRef { id: last.id, name: last.name }], seller: Some("private".into()), published_from: Some("junk".into()), published_within_h: Some(24), ..Default::default() },
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(s.filters.seller.is_none() && s.filters.published_from.is_none() && s.filters.published_within_h.is_none());
        assert!(core.search_options("kaspi.kz", &[last.id], false).await.unwrap()["attrs"].as_array().unwrap().is_empty());
    }

    fn nuxt(state: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_string(format!("<html><script>window.__NUXT__=(function(){{return {state}}}());</script></html>"))
    }
    async fn classifieds_site() -> (MockServer, Arc<Core>) {
        let srv = MockServer::start().await;
        Mock::given(path("/robots.txt")).respond_with(ResponseTemplate::new(200).set_body_string("User-agent: *\nDisallow: /api/\n")).mount(&srv).await;
        let store = Store::memory().unwrap();
        let c = |id, name: &str, path: &str| crate::olx::Category { id, parent_id: None, name: name.into(), path: path.into(), depth: 1 };
        store.replace_categories(KL, &[c(268, "Ноутбуки", "/elektronika/noutbuki"), c(5, "Кофеварки", "/elektronika/kofevarki")]).unwrap();
        let core = Core::new(store, OlxClient::new(None, Some(srv.uri())).unwrap(), Telegram::new(None).unwrap());
        (srv, core)
    }

    #[tokio::test]
    async fn classifieds_attributes_are_read_once_saved_with_the_search_and_end_up_in_the_address() {
        let (srv, core) = classifieds_site().await;
        let filters = r#"{pinia:{search:{parameters:{category:{a:{inUrl:1,paramId:143,label:"Бренд",options:[{value:"ASUS",data:{value_en:"asus"}}]}}}}}}"#;
        Mock::given(method("GET")).and(path("/elektronika/noutbuki/")).respond_with(nuxt(filters)).expect(2).mount(&srv).await;
        let o = core.search_options(KL, &[268], false).await.unwrap();
        assert_eq!((o["state"].as_bool(), o["attrs"][0]["key"].as_str()), (Some(false), Some("filter_enum_k143")));
        core.search_options(KL, &[268], false).await.unwrap(); // stored: no request
        core.search_options(KL, &[268], true).await.unwrap();
        assert_eq!(core.store.filter_catalog_load(KL).unwrap().unwrap().1.len(), 1, "replaced, not appended");
        assert!(core.search_options(KL, &[268, 5], false).await.unwrap()["attrs"].as_array().unwrap().is_empty());
        let mk = |cat: i64, value: &str| SearchInput {
            domain: KL.into(),
            filters: Filters {
                categories: vec![filters::CategoryRef { id: cat, name: "x".into() }],
                attrs: vec![crate::olx::attrs::AttrFilter { key: "filter_enum_k143".into(), values: vec![value.into()], category_id: Some(cat), ..Default::default() }],
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(core.save_search(mk(268, "acer")).await.is_err());
        assert!(core.save_search(mk(5, "asus")).await.is_err(), "another category's filter");
        let id = core.save_search(mk(268, "asus")).await.unwrap();
        let s = core.store.search(id).unwrap().unwrap();
        let mut queries = filters::build_queries(&s).unwrap();
        core.adapt_queries(KL, &mut queries).await;
        assert_eq!(crate::kaspi::classifieds::build_path(&queries[0], 1).unwrap(), "/elektronika/noutbuki/asus--143/");
    }

    #[tokio::test]
    async fn new_classifieds_ads_are_completed_from_their_own_pages() {
        let (srv, core) = classifieds_site().await;
        let list = |ids: &str| nuxt(&format!("{{pinia:{{search:{{listing:{{adverts:[{ids}]}},category:{{breadcrumbs:[\"elektronika\",\"noutbuki\"]}}}}}}}}"));
        let old = format!(r#"{{id:1,title:"a",date:"{OLD}"}}"#);
        Mock::given(path("/elektronika/noutbuki/")).respond_with(list(&old)).mount(&srv).await;
        let id = core
            .save_search(SearchInput { domain: KL.into(), filters: Filters { categories: vec![filters::CategoryRef { id: 268, name: "Ноутбуки".into() }], ..Default::default() }, ..Default::default() })
            .await
            .unwrap();
        core.run_search(id).await.unwrap();
        srv.reset().await;
        Mock::given(path("/robots.txt")).respond_with(ResponseTemplate::new(200).set_body_string("User-agent: *\nDisallow: /api/\n")).mount(&srv).await;
        Mock::given(path("/elektronika/noutbuki/")).respond_with(list(&format!(r#"{{id:2,title:"b",date:"{NEW}"}},{old}"#))).mount(&srv).await;
        let ad = r#"{fetch:{x:{advert:{itemData:{text:"Полный текст",address:"пр. Абая"},parameters:[{name:"d",label:"Диагональ",value:"15"},{name:"sostoyanie",label:"Состояние",value:"Б/у"}],images:[{src:"https://cdn.example/9.jpg"}]}}}}"#;
        Mock::given(path_regex("^/a/2/")).respond_with(nuxt(ad)).expect(1).mount(&srv).await;
        Mock::given(path_regex("^/a/1/")).respond_with(nuxt(ad)).expect(0..=1).mount(&srv).await;
        assert!(core.run_search(id).await.is_err(), "no chat is set");
        let row = core.store.listing_row(KL, 2).unwrap().unwrap();
        assert_eq!((row.description.as_str(), row.address.as_deref(), row.state.as_deref()), ("Полный текст", Some("пр. Абая"), Some("used")));
        // the retry reads nothing again but still has the details
        assert!(core.run_search(id).await.is_err());
        let mut l = Listing { id: 2, ..Default::default() };
        core.overlay_stored(id, &mut l).unwrap();
        assert_eq!((l.photo.as_deref(), l.description.as_deref()), (Some("https://cdn.example/9.jpg"), Some("Полный текст")));
        assert!(l.attrs.iter().any(|a| a.0 == "Диагональ") && l.attrs.iter().any(|a| a.0 == "Категория"));
        // one stored listing on request
        // in offline mode nothing is read on request
        let online = std::env::var_os("OLX_RADAR_OFFLINE").is_none();
        assert_eq!(core.enrich(&format!("{KL}:1")).await.unwrap(), online);
        assert!(!core.enrich(&format!("{KL}:1")).await.unwrap());
        assert!(!core.enrich("olx.pl:1").await.unwrap());
    }
}
