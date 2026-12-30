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
use crate::notify::{Note, NotifySettings, MAX_CAPTION, MAX_TEXT};
use crate::olx::profile::SourceKind;
use crate::olx::{valid_domain, Listing, OlxClient, Sort};
use crate::store::{Pending, Search, Store};
use crate::telegram::{bot_id_from_token, SendError, Telegram};

/// Result pages one request may read during a poll when all of the ads on them are new.
const POLL_PAGES: usize = 4;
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
    /// Background loading of older results (see [`crate::loader`]): wakes it up; is it running at all?
    pub(crate) loader_wake: tokio::sync::Notify,
    pub(crate) loader_on: std::sync::atomic::AtomicBool,
}

/// Which of the common filters apply (see [`Core::search_options`]).
struct FilterFlags {
    state: bool,
    exchange: bool,
    seller: bool,
    radius: bool,
    region: bool,
    period: bool,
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
        Arc::new(Self { ai, store, olx, tg, changed, pollers: Mutex::new(HashMap::new()), running: Mutex::new(()), last_export: std::sync::Mutex::new(HashMap::new()), checking: std::sync::Mutex::new(Default::default()), catalogs: std::sync::Mutex::new(HashMap::new()), expanded: std::sync::Mutex::new(Default::default()), loader_wake: Default::default(), loader_on: Default::default() })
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
        if crate::datadir::env_os("OFFLINE").is_some() {
            tracing::warn!("OLX_RADARS_QT_OFFLINE is set: scheduler and bot pollers are disabled");
            return;
        }
        let me = self.clone();
        tokio::spawn(async move { me.scheduler_loop().await });
        self.loader_on.store(true, std::sync::atomic::Ordering::Relaxed);
        let me = self.clone();
        tokio::spawn(async move { me.loader_loop().await });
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
    pub(crate) async fn adapt_queries(&self, domain: &str, queries: &mut [crate::olx::Query]) {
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
            // `seeded_at` must be the newest creation time: with another order the loaded listings do not show it,
            // and without it old ads would raise alerts
            let mut newest = vec![];
            if Sort::parse(&s.sort) != Sort::Newest && kind != SourceKind::KaspiClassifieds {
                for q in &queries {
                    newest.extend(self.olx.page(q, 0, 50).await?.items);
                }
            }
            let (items, error) = self.first_pages(s).await?;
            if let Some(e) = error {
                tracing::warn!("search {} ({}): first run incomplete: {e}", s.id, s.name);
                // what the failed request would have shown is unknown: nothing created before now may raise an alert
                newest.push(Listing { created: Some(now.to_rfc3339()), ..Default::default() });
            }
            self.store.seed_since(s.id, &items, &newest)?;
            self.store.set_load_target(s.id, Self::wanted(s))?;
            self.wake_loader(); // the rest is read in the background
            tracing::info!("search {} seeded with {} listings (silent)", s.id, items.len());
            return Ok(0);
        }
        if s.load_target == 0 {
            // a search from a version that skipped listings while loading: read it again, what is here stays
            self.store.set_load_target(s.id, Self::wanted(s))?;
            self.wake_loader();
        }
        let since = s.last_ok.as_deref().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        let mut pages = vec![];
        let mut failed = None;
        for q in &queries {
            let mut offset = 0;
            for _ in 0..POLL_PAGES {
                match self.olx.page(q, offset, 50).await {
                    Ok(p) => {
                        // everything on the page is newer than the last check: there may be more of it on the next one
                        let mut dates = p.items.iter().filter(|l| !l.promoted).filter_map(filters::listed_at).peekable();
                        let all_new = dates.peek().is_some() && dates.all(|d| since.is_some_and(|t| d > t));
                        let next = p.next.filter(|n| all_new && *n > offset);
                        pages.push(p.items);
                        match next {
                            Some(n) => offset = n,
                            None => break,
                        }
                    }
                    Err(e) => {
                        failed.get_or_insert(e);
                        break;
                    }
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

    /// Listings the user deleted on this marketplace.
    pub(crate) fn excluded_ids(&self, domain: &str) -> Result<Vec<i64>> {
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
        if crate::datadir::env_os("OFFLINE").is_some() || self.olx.kind_of(domain) != SourceKind::KaspiClassifieds || !self.store.needs_details(domain, id)? {
            return Ok(false);
        }
        let Some(row) = self.store.listing_row(domain, id)? else { return Ok(false) };
        self.read_details(domain, id, &row.url).await?;
        self.notify_changed();
        Ok(true)
    }

    /// Similar listings from the database (see [`crate::sml`]) for the listing card. The ad's own page is read first if it has not been.
    pub async fn similar(&self, key: &str) -> Result<serde_json::Value> {
        let (details, details_error) = match self.enrich(key).await {
            Ok(read) => (read, None),
            Err(e) => {
                tracing::warn!("details of {key}: {e}");
                (false, Some(e.to_string()))
            }
        };
        let (domain, id) = crate::bulk::parse_key(key)?;
        let Some(row) = self.store.listing_row(domain, id)? else { bail!("{}", crate::i18n::tr("Объявление не найдено")) };
        let store = self.store.clone();
        let (report, outlook) = tokio::task::spawn_blocking(move || anyhow::Ok((crate::sml::similar(&store, &row)?, store.flat_outlook(&row)?))).await??;
        Ok(json!({"key": key, "outlook": outlook, "items": report.items, "market": report.market, "details": details, "details_error": details_error}))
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
        if s.is_silent() {
            return; // a whole city of flats must not be sent to a (paid) model
        }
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
        if s.is_silent() {
            // nobody is to be told: remember them as handled instead of waiting for a chat
            for p in &pending {
                self.store.mark_delivered(s.id, p)?;
            }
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
        let mut sent = 0;
        let mut refused: Option<SendError> = None;
        // oldest first so the chat reads chronologically
        for p in pending.into_iter().rev() {
            if !notify.allows(&p) {
                // switched off in the settings: remember it as handled so it is not re-evaluated forever
                self.store.mark_delivered(s.id, &p)?;
                continue;
            }
            let row = self.store.assessed_row(&s.domain, p.listing.id)?;
            let note = Note::from_event(&s.domain, &p, row.as_ref());
            match self.post_note(&token, t.chat_id, &note, s.id, notify.ai_expanded).await {
                Ok(_) => {
                    self.store.mark_delivered(s.id, &p)?;
                    sent += 1;
                    tokio::time::sleep(Duration::from_millis(1100)).await;
                }
                // one message Telegram does not accept must not hold up the others; it is tried again on the next run
                Err(e @ SendError::Rejected(_)) => {
                    tracing::warn!("notification about {} refused: {e}", p.listing.id);
                    refused = Some(e);
                }
                Err(e) => bail!("{}", crate::i18n::trf("отправка в Telegram не удалась (успешно отправлено: {0}): {1}", &[&sent, &e])),
            }
        }
        if let Some(e) = refused {
            bail!("{}", crate::i18n::trf("отправка в Telegram не удалась (успешно отправлено: {0}): {1}", &[&sent, &e]));
        }
        Ok(sent)
    }

    // ---------------- Telegram output ----------------
    fn ai_available(&self) -> bool {
        let s = crate::ai::AiSettings::load(&self.store);
        s.enabled && s.is_ready()
    }

    /// Names of the characteristics the user filters this search by: they come first in its messages.
    fn wanted_attrs(&self, search_id: i64) -> Vec<String> {
        crate::ai::search_context(&self.store, search_id)
            .and_then(|c| c["attributes"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect()))
            .unwrap_or_default()
    }

    /// Send a message about a listing (with pictures, if switched on) and remember it, so that the analysis can be shown in it later.
    async fn post_note(&self, token: &str, chat_id: i64, n: &Note, search_id: i64, expanded: bool) -> std::result::Result<(), SendError> {
        let cfg = NotifySettings::load(&self.store);
        let (first, ai_on) = (self.wanted_attrs(search_id), self.ai_available());
        let expanded = expanded && ai_on && cfg.ai_analysis;
        let mut photos = crate::images::pick(&n.photos);
        photos.truncate(cfg.photos as usize);
        let kb = n.keyboard(&cfg, expanded, ai_on);
        let sent = self.tg.send_listing(token, chat_id, &n.html(&cfg, &first, expanded, MAX_TEXT), &n.html(&cfg, &first, expanded, MAX_CAPTION), &kb, &photos).await?;
        let Some(bot_id) = bot_id_from_token(token) else { return Ok(()) };
        if let Err(e) = self.store.tg_message_save(bot_id, chat_id, sent, &n.domain, n.id, &n.headline) {
            tracing::warn!("telegram: message not remembered: {e}");
        }
        // the analysis may have finished while the message was on its way
        if n.ai.is_none()
            && sent.message_id != 0
            && let Ok(Some(row)) = self.store.listing_row(&n.domain, n.id)
            && row.ai.is_some()
        {
            let late = Note { ai: row.ai, ..n.clone() };
            if let Err(e) = self.edit_note(token, chat_id, sent, &late, search_id, cfg.ai_expanded).await {
                tracing::warn!("telegram: {e}");
            }
        }
        Ok(())
    }

    async fn edit_note(&self, token: &str, chat_id: i64, m: crate::telegram::Sent, n: &Note, search_id: i64, expanded: bool) -> std::result::Result<(), SendError> {
        let cfg = NotifySettings::load(&self.store);
        let ai_on = self.ai_available();
        let expanded = expanded && ai_on && cfg.ai_analysis;
        let limit = if m.has_photo { MAX_CAPTION } else { MAX_TEXT };
        self.tg.edit(token, chat_id, m, &n.html(&cfg, &self.wanted_attrs(search_id), expanded, limit), &n.keyboard(&cfg, expanded, ai_on)).await
    }

    pub(crate) async fn send_out(&self, token: &str, chat_id: i64, out: crate::bot::Out) -> std::result::Result<(), SendError> {
        use crate::bot::Out;
        match out {
            Out::Text(t) => {
                for part in crate::notify::split_message(&t, 3800) {
                    self.tg.send(token, chat_id, &part).await?;
                }
                Ok(())
            }
            Out::Listing { note, search_id, expanded } => self.post_note(token, chat_id, &note, search_id, expanded).await,
            Out::Edit { message, note, search_id, expanded } => match self.edit_note(token, chat_id, message, &note, search_id, expanded).await {
                // the message is gone or too old to be changed: answer with a new one
                Err(SendError::Rejected(e)) => {
                    tracing::debug!("message not edited: {e}");
                    self.post_note(token, chat_id, &Note { photos: vec![], ..*note }, search_id, expanded).await
                }
                r => r,
            },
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
                let photos = self.store.listing_details(&r.domain, r.listing_id)?.map(|d| d.photos).unwrap_or_default();
                let expanded = NotifySettings::load(&self.store).ai_expanded;
                self.post_note(&token, t.chat_id, &Note::from_row(r, &photos), r.search_id, expanded).await.map_err(|e| anyhow!("{e}"))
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

    /// An analysis finished: add it to the messages already in the chats, answer whoever asked, or send an automatic
    /// follow-up for good/risky finds.
    async fn on_ai_event(&self, ev: crate::ai::analyzer::AiEvent) {
        use crate::ai::analyzer::Outcome;
        use crate::bot::Out;
        let asker = ev.job.notify_target.and_then(|id| self.store.target_by_id(id).ok().flatten());
        if let Outcome::Failed(why) = &ev.outcome {
            if asker.is_some() {
                let text = format!("❌ {}", crate::telegram::escape_html(&crate::i18n::trf("AI-анализ не удался: {0}", &[why])));
                self.send_to_target(ev.job.notify_target.unwrap_or(0), Out::Text(text)).await;
            }
            return;
        }
        let Ok(Some(row)) = self.store.assessed_row(&ev.job.domain, ev.job.listing_id) else { return };
        let Some(ai) = row.ai.clone() else { return };
        let cfg = NotifySettings::load(&self.store);
        let mut answered = false;
        for (bot_id, chat_id, message, headline) in self.store.tg_messages_of(&row.domain, row.listing_id).unwrap_or_default() {
            let approved = self.store.target(bot_id, chat_id).ok().flatten().is_some_and(|t| t.approved);
            let (true, Ok(Some(token))) = (approved, self.store.bot_token(bot_id)) else { continue };
            // the button was pressed under a message in this chat: open the answer right there
            let here = ev.job.reason == "button" && asker.as_ref().is_some_and(|t| t.bot_id == bot_id && t.chat_id == chat_id);
            let note = Note { headline, ..Note::from_row(&row, &[]) };
            match self.edit_note(&token, chat_id, message, &note, row.search_id, cfg.ai_expanded || here).await {
                Ok(()) => answered |= here,
                Err(e) => tracing::debug!("telegram: message {} not updated: {e}", message.message_id),
            }
        }
        let note = |headline: String| Box::new(Note { headline, ..Note::from_row(&row, &[]) });
        if let Some(tid) = ev.job.notify_target {
            if !answered {
                self.send_to_target(tid, Out::Listing { note: note(format!("🤖 <b>{}</b>", crate::i18n::tr("AI-анализ по вашему запросу"))), search_id: row.search_id, expanded: true }).await;
            }
            return;
        }
        if !matches!(ev.outcome, Outcome::Analyzed(_)) || !matches!(ev.job.reason.as_str(), "new" | "price_drop") {
            return;
        }
        let Some(headline) = cfg.ai_followup(&ai) else { return };
        let Ok(Some(search)) = self.store.search(row.search_id) else { return };
        let Some(tid) = search.target_id else { return };
        self.send_to_target(tid, Out::Listing { note: note(format!("<b>{headline}</b>")), search_id: row.search_id, expanded: cfg.ai_expanded }).await;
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
                            if let Some(cb) = &u.callback {
                                let _ = self.tg.answer_callback(&token, &cb.id, &crate::i18n::tr("Недоступно")).await;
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
        self.tg.send(&token, t.chat_id, &format!("✅ <b>OLX-RadaRS-QT</b>: {}", crate::i18n::tr("тестовое сообщение"))).await.map_err(|e: SendError| anyhow!("{e}"))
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
        let query = crate::text::split_phrases(&i.query).join(", ");
        if query.is_empty() && filters.categories.is_empty() {
            bail!("{}", crate::i18n::tr("Укажите поисковый запрос или выберите категорию"));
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
    /// The Kaspi sources: only what was stored per category (see `category_attributes`).
    pub async fn filter_catalog(&self, domain: &str, refresh: bool) -> Result<Arc<Vec<crate::olx::attrs::FilterDef>>> {
        if !valid_domain(domain) {
            bail!("{}", crate::i18n::trf("площадка {0} не поддерживается", &[&domain]));
        }
        if self.olx.kind_of(domain) != SourceKind::Olx {
            return Ok(Arc::new(self.store.filter_catalog_load(domain)?.map(|c| c.1).unwrap_or_default()));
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
            let fetched = self.olx.fetch_filter_catalog(domain).await.and_then(|d| {
                if d.is_empty() {
                    bail!("{}", crate::i18n::trf("{0}: список характеристик не получен (формат ответа мог измениться)", &[&domain]));
                }
                Ok(d)
            });
            match fetched {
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

    /// The definitions and the category scope an attribute choice is checked against. `None`: the choice belongs
    /// to no category of the search (the Kaspi sources: a filter belongs to exactly the category it was read from).
    async fn attr_context(&self, domain: &str, f: &Filters, a: &crate::olx::attrs::AttrFilter) -> Result<Option<(Arc<Vec<crate::olx::attrs::FilterDef>>, HashSet<i64>)>> {
        if a.category_id.is_some_and(|c| !f.categories.iter().any(|x| x.id == c)) {
            return Ok(None);
        }
        if self.olx.kind_of(domain) == SourceKind::Olx {
            return Ok(Some((self.filter_catalog(domain, false).await?, self.attr_scope(domain, f, a)?)));
        }
        let id = match (a.category_id, f.categories.as_slice()) {
            (Some(c), _) => c,
            (None, [one]) => one.id,
            _ => return Ok(None),
        };
        Ok(Some((Arc::new(self.category_attributes(domain, id, false).await?), HashSet::from([id]))))
    }

    /// Reject attribute choices that the marketplace would refuse (HTTP 400) or silently turn into an empty result.
    async fn validate_attrs(&self, domain: &str, f: &Filters) -> Result<()> {
        for a in &f.attrs {
            let Some((defs, scope)) = self.attr_context(domain, f, a).await? else {
                bail!("{}", crate::i18n::tr("Характеристика привязана к категории, которой нет в поиске"));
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

    /// Which of the common filters the source applies to these categories. For OLX the condition and exchange
    /// depend on the category: `catalogue` = look them up (needs the filter catalogue), otherwise they stay as the
    /// profile says.
    async fn filter_support(&self, domain: &str, category_ids: &[i64], catalogue: bool) -> Result<FilterFlags> {
        use crate::olx::profile::Support;
        let p = crate::olx::profile::registry().get(domain).map(|p| p.filters.clone()).unwrap_or_default();
        let has = |s: Support| s != Support::None;
        let mut s = FilterFlags { state: has(p.condition), exchange: has(p.exchange), seller: has(p.seller_type), radius: has(p.radius), region: has(p.region), period: has(p.published) };
        if catalogue && self.olx.kind_of(domain) == SourceKind::Olx {
            let defs = self.filter_catalog(domain, false).await?;
            let scope = self.scope_with_subtree(domain, category_ids).await?;
            // a parent category shows the condition when any of its sub-categories has it
            s.state &= category_ids.is_empty() || crate::olx::attrs::supports(&defs, crate::olx::attrs::STATE_KEY, &scope);
            // exchange only where the catalogue really lists it: an unknown key is not a "yes" here
            s.exchange &= defs.iter().any(|d| d.key.contains("exchange") && d.applies_to(&scope));
        }
        Ok(s)
    }

    /// What the search dialog offers for the chosen categories: attribute definitions and which of the common
    /// filters apply.
    pub async fn search_options(&self, domain: &str, category_ids: &[i64], refresh: bool) -> Result<serde_json::Value> {
        let attrs = self.attributes_for(domain, category_ids, refresh).await?;
        let s = self.filter_support(domain, category_ids, true).await?;
        Ok(json!({"attrs": attrs, "state": s.state, "exchange": s.exchange, "seller": s.seller, "radius": s.radius, "region": s.region, "period": s.period}))
    }

    /// The filters without what the source or the chosen categories do not support, and the names of what was
    /// removed. For the dialog when the category changes; saving a search never does this silently.
    pub async fn fit_filters(&self, domain: &str, f: &Filters) -> Result<(Filters, Vec<String>)> {
        if !valid_domain(domain) {
            bail!("{}", crate::i18n::trf("площадка {0} не поддерживается", &[&domain]));
        }
        let ids: Vec<i64> = f.categories.iter().map(|c| c.id).collect();
        let support = self.filter_support(domain, &ids, !f.states.is_empty() || f.exchange.is_some()).await?;
        let mut out = f.clone();
        let mut removed = vec![];
        let mut drop = |label: &str| removed.push(crate::i18n::tr(label));
        if !support.region && (f.region_id.is_some() || f.region_name.is_some()) {
            (out.region_id, out.region_name) = (None, None);
            drop("весь регион");
        }
        if !support.state && !f.states.is_empty() {
            out.states.clear();
            drop("Состояние");
        }
        if !support.exchange && f.exchange.is_some() {
            out.exchange = None;
            drop("Обмен");
        }
        if !support.seller && f.seller.is_some() {
            out.seller = None;
            drop("Продавец");
        }
        if !support.period && (f.published_within_h.is_some() || f.published_from.is_some() || f.published_to.is_some()) {
            (out.published_within_h, out.published_from, out.published_to) = (None, None, None);
            drop("Опубликовано");
        }

        out.attrs.clear();
        let wanted: Vec<_> = f.attrs.iter().filter(|a| !a.is_empty()).collect();
        if !wanted.is_empty() && self.olx.kind_of(domain) == SourceKind::Olx {
            self.scope_with_subtree(domain, &ids).await?; // a parent offers what its sub-categories have
        }
        let (mut lost, mut names) = (false, Vec::<String>::new());
        for a in wanted {
            let context = self.attr_context(domain, f, a).await?;
            let mut kept = a.clone();
            let fits = context.as_ref().is_some_and(|(defs, scope)| {
                kept.values.retain(|v| {
                    let one = crate::olx::attrs::AttrFilter { key: a.key.clone(), values: vec![v.clone()], ..Default::default() };
                    crate::olx::attrs::validate(defs, &one, scope).is_ok()
                });
                // and what is left must pass the check made when saving (a reversed range does not)
                defs.iter().any(|d| d.key == a.key && d.applies_to(scope)) && !kept.is_empty() && crate::olx::attrs::validate(defs, &kept, scope).is_ok()
            });
            if fits && kept.values.len() == a.values.len() {
                out.attrs.push(kept);
                continue;
            }
            if fits {
                out.attrs.push(kept);
            }
            lost = true;
            // the site's own name of the filter; the key is never shown
            let label = match context.as_ref().and_then(|(defs, _)| defs.iter().find(|d| d.key == a.key)) {
                Some(d) => Some(d.label.clone()),
                None => self.store.filter_catalog_load(domain)?.and_then(|c| c.1.into_iter().find(|d| d.key == a.key)).map(|d| d.label),
            };
            if let Some(l) = label.filter(|l| !names.contains(l)) {
                names.push(l);
            }
        }
        if lost {
            let title = crate::i18n::tr("Характеристики");
            removed.push(if names.is_empty() { title } else { format!("{title}: {}", names.join(", ")) });
        }
        Ok((out, removed))
    }

    /// Attribute definitions for the chosen categories (what the search dialog offers), best first.
    /// If a category has no known sub-categories yet its subtree is loaded once, because brand-like filters
    /// are defined on the leaves. The Kaspi sources have filters for exactly one category.
    pub async fn attributes_for(&self, domain: &str, category_ids: &[i64], refresh: bool) -> Result<Vec<crate::olx::attrs::FilterDef>> {
        if !valid_domain(domain) {
            bail!("{}", crate::i18n::trf("площадка {0} не поддерживается", &[&domain]));
        }
        if self.olx.kind_of(domain) != SourceKind::Olx {
            return match category_ids {
                [id] => self.category_attributes(domain, *id, refresh).await,
                _ => Ok(vec![]),
            };
        }
        let defs = self.filter_catalog(domain, refresh).await?;
        let scope = self.scope_with_subtree(domain, category_ids).await?;
        Ok(crate::olx::attrs::applicable(&defs, &scope).into_iter().cloned().collect())
    }

    /// The filters of one Kaspi category: the stored copy, otherwise read from the site and merged into the stored
    /// catalogue.
    async fn category_attributes(&self, domain: &str, id: i64, refresh: bool) -> Result<Vec<crate::olx::attrs::FilterDef>> {
        let stored: Vec<_> = self.filter_catalog(domain, false).await?.iter().filter(|d| d.categories == [id]).cloned().collect();
        // a category already read in this run may really have none
        let key = format!("{domain}:filters:{id}");
        if !refresh && (!stored.is_empty() || self.expanded.lock().unwrap_or_else(|e| e.into_inner()).contains(&key)) {
            return Ok(stored);
        }
        let unknown = || anyhow!("{}", crate::i18n::trf("категория {0} неизвестна для площадки {1}", &[&id, &domain]));
        let fetched = if self.olx.kind_of(domain) == SourceKind::KaspiShop {
            crate::kaspi::shop::category_code(id).ok_or_else(unknown)?;
            self.olx.shop_filters(domain, id).await
        } else {
            let path = self.store.categories(domain, None)?.into_iter().find(|c| c.id == id).map(|c| c.path).ok_or_else(unknown)?;
            self.olx.classifieds_filters(domain, id, &path).await
        };
        match fetched {
            // a page that changed its shape reads as "nothing": that must not erase what is stored
            Ok(fresh) if fresh.is_empty() && !stored.is_empty() => {
                tracing::warn!("filters of {domain} category {id} not refreshed: the page lists none");
                Ok(stored)
            }
            Ok(fresh) => {
                // held across load and save: two categories read at once must not overwrite each other
                let _guard = self.catalogs.lock().unwrap_or_else(|e| e.into_inner());
                let mut all = self.store.filter_catalog_load(domain)?.map(|c| c.1).unwrap_or_default();
                all.retain(|d| d.categories != [id]);
                all.extend(fresh.iter().cloned());
                self.store.filter_catalog_save(domain, &all)?;
                // marked only now: a second caller must not take an unfinished read for "no filters"
                self.expanded.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
                Ok(fresh)
            }
            Err(e) => {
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
        let searches = self.store.searches().unwrap_or_default();
        // by search id; the requests one by one are only in the figures of a search
        let loading: serde_json::Map<_, _> = searches
            .iter()
            .filter_map(|s| {
                let mut v = serde_json::to_value(self.store.load_progress(s).ok()?).ok()?;
                v.as_object_mut()?.remove("requests");
                Some((s.id.to_string(), v))
            })
            .collect();
        json!({
            "bots": self.store.bots().unwrap_or_default(),
            "targets": self.store.targets().unwrap_or_default(),
            "searches": searches,
            "loading": loading,
            "domains": crate::olx::domains(),
            "ai": self.ai_state(),
            "checking": self.checking.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect::<Vec<_>>(),
            "notify": NotifySettings::load(&self.store),
            "images": crate::images::ImageSettings::load(&self.store),
            "photo_ai": crate::realty::photos::PhotoSettings::load(&self.store),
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
    Note::from_event(&s.domain, p, None).html(&NotifySettings::default(), &[], false, MAX_TEXT)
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
        Mock::given(path("/bot1:T/sendMessage")).respond_with(ResponseTemplate::new(500).set_body_json(json!({"ok":false,"error_code":500,"description":"boom"}))).up_to_n_times(crate::retry::ATTEMPTS as u64).mount(&tg).await;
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
    async fn notification_carries_buttons_and_the_score_when_an_analysis_exists() {
        let e = env().await;
        ai_row(&e.core, 1, 92, "low");
        e.core.deliver(&e.search, vec![pending(1, None, false), pending(2, Some(20.0), false)]).await.unwrap();
        let b = bodies(&e).await;
        assert_eq!(b.len(), 2);
        // oldest first: listing 2 (a price drop, no analysis), then listing 1 (new, analysed)
        assert!(b[0]["text"].as_str().unwrap().contains("📉") && !b[0]["text"].as_str().unwrap().contains("/100"));
        let t = b[1]["text"].as_str().unwrap();
        assert!(t.contains("<b>92/100</b>") && t.contains("pl:1") && !t.contains("Кратко"), "the score is shown, the analysis is not: {t}");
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
        use crate::ai::analyzer::{AiEvent, Outcome};
        let e = env().await;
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

    fn set_photos(e: &Env, photos: u8) {
        NotifySettings { photos, ..Default::default() }.save(&e.core.store).unwrap();
    }
    async fn ok(e: &Env, method: &str, result: Value) {
        Mock::given(path(format!("/bot1:T/{method}"))).respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true, "result": result}))).mount(&e.tg).await;
    }
    async fn sent_bodies(e: &Env, method: &str) -> Vec<Value> {
        e.tg.received_requests().await.unwrap().iter().filter(|r| r.url.path().ends_with(method)).map(|r| serde_json::from_slice(&r.body).unwrap()).collect()
    }

    #[tokio::test]
    async fn the_card_gets_similar_listings_without_any_request() {
        let e = env().await;
        for (id, title) in [(21, "iPhone 13 128GB"), (22, "Айфон 13 128 гб"), (23, "iPhone 14 128GB"), (24, "Стол")] {
            e.core.store.c().execute("INSERT INTO listings(search_id,listing_id,title,url,price,currency,price_local,first_seen,notified,domain) VALUES(?1,?2,?3,'https://x/1',10,'PLN',10,'2026-12-01T00:00:00Z',1,'olx.pl')", rusqlite::params![e.search.id, id, title]).unwrap();
        }
        let v = e.core.similar("olx.pl:21").await.unwrap();
        assert_eq!((v["items"].as_array().unwrap().len(), v["items"][0]["key"].as_str(), v["items"][0]["kind"].as_str()), (1, Some("olx.pl:22"), Some("same_model")), "{v}");
        assert!(v["market"].is_null() && v["details"] == false, "{v}");
        assert!(e.core.similar("olx.pl:404").await.is_err());
    }

    /// Real adverts and a real model, the whole way: search → ad pages → scores → comparison → the saved report.
    /// `OLX_TEST_AI_URL=http://[::1]:8090/v1 OLX_TEST_AI_MODEL=… cargo test --lib live_search_to_comparison -- --ignored --nocapture`
    /// (`OLX_TEST_AI_NOTHINK=1` switches the thinking off).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "contacts obyavleniya.kaspi.kz and a model"]
    async fn live_search_to_comparison() {
        let (Ok(url), Ok(model)) = (std::env::var("OLX_TEST_AI_URL"), std::env::var("OLX_TEST_AI_MODEL")) else {
            eprintln!("OLX_TEST_AI_URL / OLX_TEST_AI_MODEL not set: skipped");
            return;
        };
        let core = Core::new(Store::memory().unwrap(), OlxClient::new(None, None).unwrap(), Telegram::new(Some("http://127.0.0.1:1".into())).unwrap());
        let ai = crate::ai::AiSettings { enabled: true, provider: "openai".into(), endpoint: url, model, timeout_s: 300, disable_thinking: std::env::var("OLX_TEST_AI_NOTHINK").is_ok(), ..Default::default() };
        ai.save(&core.store).unwrap();
        const D: &str = "obyavleniya.kaspi.kz";
        let laptops = core.categories(D, false).await.unwrap().into_iter().find(|c| c.path.ends_with("/noutbuki")).unwrap();
        let input = json!({"domain": D, "query": "macbook air", "max_price": 500000, "city": "Алматы", "filters": {"categories": [{"id": laptops.id, "name": laptops.name}]}});
        let id = core.save_search(serde_json::from_value(input).unwrap()).await.unwrap();
        core.run_search(id).await.unwrap();
        let rows: Vec<_> = core.store.newest_listings(100).unwrap().into_iter().filter(|r| r.title.to_lowercase().contains("air") && r.price.is_some()).take(3).collect();
        eprintln!("{} listings stored, {} taken", core.store.search(id).unwrap().unwrap().total_listings, rows.len());
        assert!(rows.len() >= 2);
        let provider = crate::ai::provider::build(&ai).unwrap();
        for r in &rows {
            let similar = core.similar(&r.key()).await.unwrap();
            let job = crate::ai::queue::Job { id: 0, domain: r.domain.clone(), listing_id: r.listing_id, status: "running".into(), reason: "manual".into(), attempts: 1, error: None, title: None, notify_target: None };
            let started = std::time::Instant::now();
            let outcome = core.ai.process(&job, provider.as_ref()).await;
            let row = core.store.listing_row(&r.domain, r.listing_id).unwrap().unwrap();
            eprintln!("\n=== {} | {:?} {:?} | {:?} | {:.1} s\nmarket {}\nsimilar {}", row.title, row.price, row.state, outcome, started.elapsed().as_secs_f32(), similar["market"], similar["items"].as_array().unwrap().iter().take(4).map(|i| format!("{} {} {}", i["score"], i["kind"], i["title"])).collect::<Vec<_>>().join(" ; "));
            outcome.unwrap();
            eprintln!("{}", Note::from_row(&row, &[]).html(&NotifySettings::default(), &[], true, MAX_TEXT));
        }
        let keys: Vec<String> = rows.iter().map(|r| r.key()).collect();
        let started = std::time::Instant::now();
        let new = crate::ai::compare::compare_or_saved(&core.store, &keys, false).await.unwrap();
        eprintln!("\n=== comparison, {:.1} s\n{}", started.elapsed().as_secs_f32(), new.report.result);
        let again = crate::ai::compare::compare_or_saved(&core.store, &keys, false).await.unwrap();
        assert!(!new.saved && again.saved && again.report.result == new.report.result);
    }

    #[tokio::test]
    async fn one_picture_carries_the_whole_message_as_its_caption() {
        let e = env().await;
        ok(&e, "sendPhoto", json!({"message_id": 70})).await;
        e.core.deliver(&e.search, vec![with_photos(pending(1, None, false), &[IMG1, IMG2])]).await.unwrap();
        assert_eq!(calls(&e).await, ["sendPhoto"], "one message, nothing duplicated");
        let b = &sent_bodies(&e, "sendPhoto").await[0];
        assert_eq!(b["photo"], "https://frankfurt.apollo.olxcdn.com/v1/files/aaa-KZ/image;s=800x600", "the original address, normalised");
        assert!(b["caption"].as_str().unwrap().contains("Rower 1") && b["reply_markup"].is_object() && b["parse_mode"] == "HTML");
        let m = &e.core.store.tg_messages_of("olx.pl", 1).unwrap()[0];
        assert_eq!((m.0, m.1, m.2), (1, 42, crate::telegram::Sent { message_id: 70, has_photo: true }));
    }

    #[tokio::test]
    async fn pictures_can_be_switched_off_or_doubled() {
        let e = env().await;
        set_photos(&e, 0);
        e.core.deliver(&e.search, vec![with_photos(pending(1, None, false), &[IMG1, IMG2])]).await.unwrap();
        assert_eq!(calls(&e).await, ["sendMessage"]);
        let e = env().await;
        set_photos(&e, 2);
        ok(&e, "sendMediaGroup", json!([])).await;
        e.core.deliver(&e.search, vec![with_photos(pending(1, None, false), &[IMG1, IMG2, "https://x.example.com/third.jpg"])]).await.unwrap();
        assert_eq!(calls(&e).await, ["sendMediaGroup", "sendMessage"]);
        assert_eq!(sent_bodies(&e, "sendMediaGroup").await[0]["media"].as_array().unwrap().len(), 2);
        let text = &bodies(&e).await[0];
        assert!(text["text"].as_str().unwrap().contains("Rower 1") && text["reply_markup"].is_object());
    }

    #[tokio::test]
    async fn telegram_refusing_the_pictures_does_not_lose_the_notification() {
        let e = env().await;
        let refuse = ResponseTemplate::new(400).set_body_json(json!({"ok": false, "error_code": 400, "description": "Bad Request: failed to get HTTP URL content"}));
        Mock::given(path_regex_photo()).respond_with(refuse).mount(&e.tg).await;
        set_photos(&e, 2);
        let sent = e.core.deliver(&e.search, vec![with_photos(pending(1, None, false), &[IMG1, IMG2])]).await.unwrap();
        assert_eq!(sent, 1, "text delivered");
        assert_eq!(calls(&e).await, ["sendMediaGroup", "sendPhoto", "sendPhoto", "sendMessage"], "a refusal is not repeated");
        let n: i64 = e.core.store.c().query_row("SELECT COUNT(*) FROM listings WHERE listing_id=1 AND notified=1", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "and remembered as delivered");
    }

    #[tokio::test]
    async fn a_refused_message_does_not_hold_up_the_others() {
        let e = env().await;
        e.tg.reset().await;
        let refuse = ResponseTemplate::new(400).set_body_json(json!({"ok": false, "error_code": 400, "description": "Bad Request: can't parse entities"}));
        Mock::given(path("/bot1:T/sendMessage")).and(wiremock::matchers::body_string_contains("Rower 2")).respond_with(refuse).mount(&e.tg).await;
        ok(&e, "sendMessage", json!({"message_id": 5})).await;
        assert!(e.core.deliver(&e.search, vec![pending(1, None, false), pending(2, None, false)]).await.is_err(), "the problem is reported");
        let ids: Vec<i64> = { let c = e.core.store.c(); let mut s = c.prepare("SELECT listing_id FROM listings WHERE notified=1").unwrap(); s.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect() };
        assert_eq!(ids, [1]);
    }

    fn ai_on(core: &Core) {
        crate::ai::AiSettings { enabled: true, provider: "openai".into(), endpoint: "http://x/v1".into(), model: "m".into(), ..Default::default() }.save(&core.store).unwrap();
    }
    fn job(id: i64, reason: &str, notify: Option<i64>) -> crate::ai::queue::Job {
        crate::ai::queue::Job { id: 0, domain: "olx.pl".into(), listing_id: id, status: "running".into(), reason: reason.into(), attempts: 1, error: None, title: None, notify_target: notify }
    }

    #[tokio::test]
    async fn a_finished_analysis_is_added_to_the_message_already_in_the_chat() {
        use crate::ai::analyzer::{AiEvent, Outcome};
        let e = env().await;
        ai_on(&e.core);
        ok(&e, "sendPhoto", json!({"message_id": 70})).await;
        ok(&e, "editMessageCaption", json!({})).await;
        e.core.deliver(&e.search, vec![with_photos(pending(1, Some(20.0), false), &[IMG1])]).await.unwrap();
        ai_row(&e.core, 1, 55, "low");
        e.core.on_ai_event(AiEvent { job: job(1, "new", None), outcome: Outcome::Analyzed(55) }).await;
        assert_eq!(calls(&e).await, ["sendPhoto", "editMessageCaption"], "no second message");
        let b = &sent_bodies(&e, "editMessageCaption").await[0];
        let t = b["caption"].as_str().unwrap();
        assert!(b["message_id"] == 70 && t.contains("<b>55/100</b>") && t.contains("📉") && !t.contains("Кратко"), "{t}");
        assert_eq!(b["reply_markup"]["inline_keyboard"][0][0]["callback_data"], "show:olx.pl:1");
        // asked for with the button under the message: opened right there
        e.core.on_ai_event(AiEvent { job: job(1, "button", Some(1)), outcome: Outcome::Analyzed(55) }).await;
        let b = sent_bodies(&e, "editMessageCaption").await;
        assert!(b.len() == 2 && b[1]["caption"].as_str().unwrap().contains("Кратко"));
        assert_eq!(calls(&e).await.len(), 3, "and not sent once more");
        // the asker also learns about a failure
        e.core.on_ai_event(AiEvent { job: job(1, "button", Some(1)), outcome: Outcome::Failed("нет связи".into()) }).await;
        assert!(bodies(&e).await[0]["text"].as_str().unwrap().contains("нет связи"));
    }

    #[tokio::test]
    async fn the_analysis_opens_and_closes_in_place() {
        let e = env().await;
        ai_on(&e.core);
        ai_row(&e.core, 1, 92, "low");
        ok(&e, "editMessageText", json!({})).await;
        ok(&e, "answerCallbackQuery", json!(true)).await;
        let press = |data: &str| crate::telegram::Incoming { update_id: 1, chat_id: 42, chat_title: String::new(), text: String::new(),
            callback: Some(crate::telegram::Callback { id: "c".into(), data: data.into(), message: crate::telegram::Sent { message_id: 9, has_photo: false } }) };
        for data in ["show:olx.pl:1", "hide:olx.pl:1"] {
            for o in crate::bot::handle(&e.core, 1, &press(data)).await {
                e.core.send_out("1:T", 42, o).await.unwrap();
            }
        }
        let b = sent_bodies(&e, "editMessageText").await;
        assert!(b[0]["text"].as_str().unwrap().contains("Кратко") && b[0]["reply_markup"]["inline_keyboard"][0][0]["callback_data"] == "hide:olx.pl:1");
        assert!(!b[1]["text"].as_str().unwrap().contains("Кратко") && b[1]["reply_markup"]["inline_keyboard"][0][0]["callback_data"] == "show:olx.pl:1");
        assert!(bodies(&e).await.is_empty(), "nothing new in the chat");
    }

    #[tokio::test]
    async fn unusable_urls_are_never_sent_to_telegram() {
        let e = env().await;
        set_photos(&e, 2);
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
    use crate::olx::Query;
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
    async fn the_first_run_seeds_one_page_and_the_loading_continues_to_the_target_and_the_end() {
        let srv = MockServer::start().await;
        Mock::given(path("/api/v1/offers")).respond_with(catalogue(420)).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(input(&[])).await.unwrap();
        let e = core.load_more(id, 1).await.unwrap_err().to_string();
        assert!(e.contains("Сначала выполните"), "{e}");
        core.run_search(id).await.unwrap();
        let get = || core.store.search(id).unwrap().unwrap();
        assert_eq!((get().total_listings, get().load_target), (50, crate::loader::FIRST_LOAD));
        while core.load_step(id).await.unwrap() {}
        assert_eq!((get().total_listings, get().has_more), (300, true));
        assert!(core.load_more(id, 2).await.unwrap().contains("100"));
        assert!(core.load_more(id, 1).await.unwrap().contains("20"));
        assert_eq!((get().total_listings, get().has_more), (420, false));
        assert_eq!(core.store.load_progress(&get()).unwrap().state, "complete");
        assert_eq!(core.load_more(id, 1).await.unwrap(), "Новых объявлений не найдено");
        assert!(core.store.ai_jobs(10).unwrap().is_empty());
    }

    #[tokio::test]
    async fn every_phrase_and_city_gets_its_page_and_repeats_are_stored_once() {
        let srv = MockServer::start().await;
        Mock::given(path("/api/v1/offers")).respond_with(catalogue(60)).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(SearchInput { query: " iphone 15 ,, IPHONE 15, айфон  15 ".into(), ..input(&[1, 2]) }).await.unwrap();
        let s = core.store.search(id).unwrap().unwrap();
        assert_eq!(s.query, "iphone 15, айфон 15");
        core.run_search(id).await.unwrap();
        while core.load_step(id).await.unwrap() {}
        let s = core.store.search(id).unwrap().unwrap();
        assert_eq!(s.total_listings, 120, "both phrases find the same 60 per city");
        let p = core.store.load_progress(&s).unwrap();
        assert_eq!(p.requests.iter().map(|l| l.label.as_str()).collect::<Vec<_>>(), ["iphone 15 · c1", "iphone 15 · c2", "айфон 15 · c1", "айфон 15 · c2"]);
        assert_eq!((p.state, p.scanned), ("complete", 240));
        // one phrase more: nothing is lost, only its own requests are read
        srv.reset().await;
        Mock::given(path("/api/v1/offers")).and(query_param("query", "apple")).respond_with(offers(900_001..900_003, OLD)).up_to_n_times(2).mount(&srv).await;
        Mock::given(path("/api/v1/offers")).respond_with(offers(0..0, OLD)).mount(&srv).await;
        core.save_search(SearchInput { id, query: "iphone 15, айфон 15, apple".into(), ..input(&[1, 2]) }).await.unwrap();
        assert_eq!(core.store.search(id).unwrap().unwrap().total_listings, 120);
        while core.load_step(id).await.unwrap() {}
        assert_eq!(core.store.search(id).unwrap().unwrap().total_listings, 122);
        assert!(srv.received_requests().await.unwrap().iter().all(|r| r.url.as_str().contains("apple")));
        // a phrase less is another search: it starts over
        core.save_search(SearchInput { id, query: "apple".into(), ..input(&[1, 2]) }).await.unwrap();
        assert_eq!(core.store.search(id).unwrap().unwrap().total_listings, 0);
    }

    #[tokio::test]
    async fn a_failing_request_waits_while_the_others_go_on_and_a_refused_one_is_reported() {
        let srv = MockServer::start().await;
        let good = catalogue(80);
        Mock::given(path("/api/v1/offers")).and(query_param("city_id", "2")).respond_with(ResponseTemplate::new(500)).mount(&srv).await;
        Mock::given(path("/api/v1/offers")).and(query_param("city_id", "3")).respond_with(ResponseTemplate::new(400)).mount(&srv).await;
        Mock::given(path("/api/v1/offers")).respond_with(good).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(input(&[1, 2, 3])).await.unwrap();
        core.run_search(id).await.unwrap(); // a partial first run is kept
        while core.load_step(id).await.unwrap() {}
        let s = core.store.search(id).unwrap().unwrap();
        assert_eq!(s.total_listings, 80);
        let p = core.store.load_progress(&s).unwrap();
        assert_eq!(p.requests.iter().map(|l| l.status.as_str()).collect::<Vec<_>>(), ["complete", "waiting", "failed"]);
        assert_eq!((p.state, p.found), ("waiting_retry", None), "never called complete");
        assert!(p.retry_at.is_some() && p.requests[2].error.as_deref().unwrap().contains("400"));
        // the site is back: "load more" tries again at once
        srv.reset().await;
        Mock::given(path("/api/v1/offers")).respond_with(catalogue(80)).mount(&srv).await;
        core.load_more(id, 4).await.unwrap();
        let s = core.store.search(id).unwrap().unwrap();
        assert_eq!((s.total_listings, core.store.load_progress(&s).unwrap().state), (240, "complete"));
        // the first request of all failing with nothing read is an error
        srv.reset().await;
        Mock::given(path("/api/v1/offers")).respond_with(ResponseTemplate::new(400)).mount(&srv).await;
        let first = core.save_search(input(&[2])).await.unwrap();
        assert!(core.run_search(first).await.is_err());
        assert!(core.store.search(first).unwrap().unwrap().seeded_at.is_none());
    }

    /// Answers like the real site: newest renewal first, 15 promoted ads (positions, not ids) on top of `limit`, links, a cap of 1000.
    /// Ad `i` was renewed `i * step_h` hours ago; every third one was created years before.
    fn olx_like(total: i64, step_h: i64) -> impl Fn(&Request) -> ResponseTemplate {
        move |r| {
            let (offset, limit) = (param(r, "offset").unwrap(), param(r, "limit").unwrap());
            let price = |i: i64| 1000 + i * 7919 % 100_000;
            let bound = |k: &str| r.url.query_pairs().find(|(x, _)| x == k).and_then(|(_, v)| v.parse::<f64>().ok());
            let (from, to) = (bound("filter_float_price:from").unwrap_or(0.0), bound("filter_float_price:to").unwrap_or(f64::MAX));
            let all: Vec<i64> = (1..=total).filter(|i| (from..=to).contains(&(price(*i) as f64))).collect();
            let shown = (all.len() as i64).min(1000);
            let now = chrono::Utc::now();
            let ad = |i: i64| {
                let at = now - chrono::Duration::hours(i * step_h) - chrono::Duration::minutes(5);
                let created = if i % 3 == 0 { OLD.to_string() } else { at.to_rfc3339() };
                json!({"id": i, "title": format!("t{i}"), "url": format!("https://x/{i}"), "created_time": created, "last_refresh_time": at.to_rfc3339(),
                       "params": [{"key": "price", "value": {"value": price(i), "currency": "KZT"}}]})
            };
            let mut data: Vec<_> = (0..15).map(|n| ad(all[(offset + n * 37) as usize % all.len()])).collect();
            data.extend((offset..shown.min(offset + limit)).map(|n| ad(all[n as usize])));
            let mut links = json!({"self": {"href": format!("https://x/?offset={offset}&limit={limit}")}});
            if offset + limit < shown {
                links["next"] = json!({"href": format!("https://x/?offset={}&limit={limit}", offset + limit)});
            }
            ResponseTemplate::new(200).set_body_json(json!({"data": data, "metadata": {"promoted": (0..15).collect::<Vec<_>>(), "total_elements": shown}, "links": links}))
        }
    }

    #[tokio::test]
    async fn three_months_are_loaded_without_gaps_through_errors_and_a_restart() {
        let srv = MockServer::start().await;
        // 800 ads over 133 days; the third page fails, the fifth one never answers properly
        Mock::given(path("/api/v1/offers")).and(query_param("offset", "100")).respond_with(ResponseTemplate::new(500)).up_to_n_times(3).mount(&srv).await;
        Mock::given(path("/api/v1/offers")).and(query_param("offset", "200")).respond_with(ResponseTemplate::new(200).set_body_string("<html>")).up_to_n_times(1).mount(&srv).await;
        Mock::given(path("/api/v1/offers")).respond_with(olx_like(800, 4)).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(SearchInput { filters: Filters { published_within_h: Some(90 * 24), ..Default::default() }, ..input(&[]) }).await.unwrap();
        core.run_search(id).await.unwrap();
        while core.load_step(id).await.unwrap() {}
        let get = || core.store.search(id).unwrap().unwrap();
        assert_eq!(core.store.load_progress(&get()).unwrap().state, "waiting_retry");
        // the pause is over; a new engine on the same database goes on from there
        for _ in 0..2 {
            core.store.c().execute("UPDATE search_loads SET retry_at='2020-01-01T00:00:00+00:00' WHERE status='waiting'", []).unwrap();
            while core.load_step(id).await.unwrap() {}
        }
        let ids = core.store.listing_ids(id).unwrap();
        let inside: HashSet<i64> = (1..=800).filter(|i| i * 4 < 90 * 24).collect();
        let missing: Vec<_> = inside.difference(&ids).collect();
        assert!(missing.is_empty(), "missing {missing:?}");
        assert_eq!(ids.difference(&inside).count(), 0, "nothing older than the period");
        let p = core.store.load_progress(&get()).unwrap();
        assert_eq!((p.state, get().has_more), ("complete", false));
        assert!(p.scanned <= 650, "reading stops at the start of the period");
    }

    #[tokio::test]
    async fn a_list_cut_off_by_the_site_is_read_in_price_ranges_and_never_called_complete() {
        let srv = MockServer::start().await;
        Mock::given(path("/api/v1/offers")).respond_with(olx_like(2600, 1)).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(SearchInput { filters: Filters { published_within_h: Some(365 * 24), ..Default::default() }, ..input(&[]) }).await.unwrap();
        core.run_search(id).await.unwrap();
        tokio::time::timeout(Duration::from_secs(60), async { while core.load_step(id).await.unwrap() {} }).await.expect("ends");
        let s = core.store.search(id).unwrap().unwrap();
        let p = core.store.load_progress(&s).unwrap();
        assert_eq!((p.state, p.found, p.found_is_minimum, s.has_more), ("site_limited", Some(1000), true, false));
        assert_eq!(s.total_listings, 2600, "{:?}", p.requests.iter().map(|l| (&l.label, l.scanned, &l.status)).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn an_ad_published_while_loading_is_still_announced_and_a_burst_is_read_to_its_end() {
        let srv = MockServer::start().await;
        Mock::given(path("/api/v1/offers")).respond_with(catalogue(60)).mount(&srv).await;
        let core = core_for(&srv).await;
        let id = core.save_search(input(&[])).await.unwrap();
        core.run_search(id).await.unwrap();
        srv.reset().await;
        // 130 new ads since the last check: three pages
        Mock::given(path("/api/v1/offers")).respond_with(|r: &Request| {
            let o = param(r, "offset").unwrap();
            offers((o..130.min(o + 50)).map(|i| 5000 + i), NEW)
        }).mount(&srv).await;
        core.load_step(id).await.unwrap();
        let unsent = |c: &Arc<Core>| c.store.c().query_row("SELECT COUNT(*) FROM listings WHERE notified=0", [], |r| r.get::<_, i64>(0)).unwrap();
        assert!(unsent(&core) > 0, "left for the next check to announce");
        let _ = core.run_search(id).await; // no chat: they stay unsent
        assert_eq!(unsent(&core), 130);
    }

    #[tokio::test]
    async fn a_category_without_words_is_enough_on_every_marketplace() {
        let srv = MockServer::start().await;
        let core = core_for(&srv).await;
        let c = |id| crate::olx::Category { id, parent_id: None, name: "Телефоны".into(), path: "x".into(), depth: 1 };
        core.store.replace_categories("olx.pl", &[c(85)]).unwrap();
        for (domain, id) in [("olx.pl", 85), ("kaspi.kz", 22)] {
            let i = SearchInput { domain: domain.into(), query: " , ".into(), filters: Filters { categories: vec![filters::CategoryRef { id, name: "Телефоны".into() }], ..Default::default() }, ..Default::default() };
            let s = core.prepare_search(i).await.unwrap();
            assert_eq!((s.query.as_str(), s.name.as_str()), ("", "Телефоны"));
        }
        let q = Query { domain: "kaspi.kz".into(), category_id: Some(22), ..Default::default() };
        assert!(!crate::kaspi::shop::params(&q, 0).iter().any(|p| p.0 == "text"), "an empty text gives an empty answer");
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
        assert!(error(SearchInput { query: " ".into(), ..input(&[]) }).await.contains("выберите категорию"));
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
        // the mock serves nothing: the filters cannot be read, which is an error and not "no filters"
        assert!(core.search_options("kaspi.kz", &[last.id], false).await.is_err());
        assert!(core.search_options("kaspi.kz", &[last.id, 1], false).await.unwrap()["attrs"].as_array().unwrap().is_empty());
    }

    fn shop_filters_body() -> String {
        std::fs::read_to_string(format!("{}/fixtures/kaspi-filters.json", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }
    const PHONES: i64 = 22;
    fn choice(key: &str, values: &[&str], cat: i64) -> crate::olx::attrs::AttrFilter {
        crate::olx::attrs::AttrFilter { key: key.into(), values: values.iter().map(|v| v.to_string()).collect(), category_id: Some(cat), ..Default::default() }
    }
    fn in_categories(ids: &[i64], attrs: Vec<crate::olx::attrs::AttrFilter>) -> Filters {
        Filters { categories: ids.iter().map(|id| filters::CategoryRef { id: *id, name: format!("c{id}") }).collect(), attrs, ..Default::default() }
    }

    #[tokio::test]
    async fn kaspi_shop_attributes_are_read_cached_validated_and_reach_the_request() {
        let srv = MockServer::start().await;
        let filters = Mock::given(method("GET"))
            .and(path("/yml/product-view/pl/filters"))
            .and(query_param("q", ":category:Smartphones"))
            .and(query_param("page", "0"))
            .and(query_param("sort", "relevance"))
            .and(query_param("c", crate::kaspi::shop::DEFAULT_CITY))
            .respond_with(ResponseTemplate::new(200).set_body_string(shop_filters_body()))
            .expect(2)
            .mount_as_scoped(&srv)
            .await;
        let core = core_for(&srv).await;
        let o = core.search_options("kaspi.kz", &[PHONES], false).await.unwrap();
        for flag in ["state", "exchange", "seller", "radius", "region", "period"] {
            assert_eq!(o[flag], false, "{flag}");
        }
        let keys: Vec<&str> = o["attrs"].as_array().unwrap().iter().filter_map(|a| a["key"].as_str()).collect();
        assert_eq!(keys, ["shop:manufacturerName", "shop:Smartphones*Memory size", "shop:Smartphones*5G", "shop:Smartphones*Battery capacity"]);
        assert_eq!((o["attrs"][1]["values"][0]["value"].as_str(), o["attrs"][3]["unit"].as_str()), (Some("128 ГБ"), Some("мАч")));
        core.search_options("kaspi.kz", &[PHONES], false).await.unwrap(); // stored: no request
        core.search_options("kaspi.kz", &[PHONES], true).await.unwrap();
        assert!(srv.received_requests().await.unwrap().iter().all(|r| !r.url.query_pairs().any(|(k, _)| k == "text")));
        assert_eq!(core.store.filter_catalog_load("kaspi.kz").unwrap().unwrap().1.len(), 4, "replaced, not appended");
        drop(filters);

        let mk = |cats: &[i64], a: crate::olx::attrs::AttrFilter| SearchInput { domain: "kaspi.kz".into(), filters: in_categories(cats, vec![a]), ..Default::default() };
        assert!(core.save_search(mk(&[PHONES], choice("shop:Smartphones*Memory size", &["1 ТБ"], PHONES))).await.is_err(), "no such value");
        assert!(core.save_search(mk(&[PHONES], choice("shop:allMerchants", &["x"], PHONES))).await.is_err(), "not an attribute");
        assert!(core.save_search(mk(&[PHONES], choice("shop:manufacturerName", &["Acme"], 2))).await.is_err(), "a category that is not searched");
        let mut i = mk(&[PHONES], choice("shop:Smartphones*Memory size", &["128 ГБ", "256 ГБ"], PHONES));
        i.filters.attrs.push(choice("shop:manufacturerName", &["Acme"], PHONES));
        let id = core.save_search(i).await.unwrap();
        let s = core.store.search(id).unwrap().unwrap();
        let queries = filters::build_queries(&s).unwrap();
        let q = crate::kaspi::shop::params(&queries[0], 0).into_iter().find(|p| p.0 == "q").unwrap().1;
        assert_eq!(q, ":category:Smartphones:Smartphones*Memory size:128 ГБ:Smartphones*Memory size:256 ГБ:manufacturerName:Acme");
        assert!(core.search_options("kaspi.kz", &[PHONES, 2], false).await.unwrap()["attrs"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_broken_attribute_answer_is_an_error_and_is_not_cached() {
        for body in ["<html>", r#"{"data":{"cards":[]}}"#, r#"{"data":{"filters":[]}}"#] {
            let srv = MockServer::start().await;
            Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_string(body)).expect(2).mount(&srv).await;
            let core = core_for(&srv).await;
            for _ in 0..2 {
                let e = core.search_options("kaspi.kz", &[PHONES], false).await.unwrap_err().to_string();
                assert!(e.contains("список характеристик не получен"), "{e}");
            }
            assert!(core.store.filter_catalog_load("kaspi.kz").unwrap().is_none());
        }
        let srv = MockServer::start().await;
        Mock::given(path("/api/v1/offers/metadata/filters/")).respond_with(ResponseTemplate::new(200).set_body_string(r#"{"data":{}}"#)).mount(&srv).await;
        let e = core_for(&srv).await.search_options("olx.pl", &[], false).await.unwrap_err().to_string();
        assert!(e.contains("список характеристик не получен"), "{e}");
    }

    #[tokio::test]
    async fn options_and_fit_filters_follow_the_source_and_the_category() {
        let srv = MockServer::start().await;
        let mut catalogue: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{}/fixtures/olx.kz.filters.json", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
        catalogue["data"]["filter_bool_exchange"] = json!([{"label": "Обмен", "type": "checkbox", "options": [{"categories": [38]}], "values": []}]);
        Mock::given(path("/api/v1/offers/metadata/filters/")).respond_with(ResponseTemplate::new(200).set_body_json(catalogue)).mount(&srv).await;
        Mock::given(path("/yml/product-view/pl/filters")).respond_with(ResponseTemplate::new(200).set_body_string(shop_filters_body())).mount(&srv).await;
        let core = core_for(&srv).await;
        let c = |id, parent_id, name: &str| crate::olx::Category { id, parent_id, name: name.into(), path: name.into(), depth: 1 };
        core.store.replace_categories("olx.kz", &[c(1, None, "Недвижимость"), c(38, None, "Компьютеры"), c(44, None, "Телефоны"), c(85, Some(44), "Смартфоны")]).unwrap();
        let flags = |o: serde_json::Value| ["state", "exchange", "seller", "radius", "region", "period"].map(|k| o[k].as_bool().unwrap());
        let options = async |domain: &str, ids: &[i64]| flags(core.search_options(domain, ids, false).await.unwrap());
        assert_eq!(options("olx.kz", &[38]).await, [true, true, true, true, true, true]);
        assert_eq!(options("olx.kz", &[85]).await, [false, false, true, true, true, true], "the trimmed catalogue lists no condition for phones");
        assert_eq!(options("olx.kz", &[1]).await, [false, false, true, true, true, true]);
        assert_eq!(options("olx.kz", &[]).await, [true, false, true, true, true, true]);
        assert_eq!(options(KL, &[]).await, [false, false, true, false, false, true]);
        assert_eq!(options("kaspi.kz", &[]).await, [false; 6]);

        let full = |ids: &[i64], attrs| Filters {
            region_id: Some(1),
            states: vec!["used".into()],
            exchange: Some(true),
            seller: Some("private".into()),
            published_within_h: Some(24),
            ..in_categories(ids, attrs)
        };
        // the category changed from phones to real estate
        let phone = choice("filter_enum_mobile_phone_manufacturer", &["2065"], 85);
        let (fit, removed) = core.fit_filters("olx.kz", &full(&[1], vec![phone.clone()])).await.unwrap();
        assert_eq!((fit.states.len(), fit.exchange, fit.seller.is_some(), fit.region_id, fit.attrs.len()), (0, None, true, Some(1), 0));
        assert_eq!(removed, ["Состояние", "Обмен", "Характеристики: Марка телефона"]);
        // a parent offers the attributes of its sub-categories; only the unknown value goes
        let two = choice("filter_enum_mobile_phone_manufacturer", &["2065", "999999"], 44);
        let (fit, removed) = core.fit_filters("olx.kz", &in_categories(&[44], vec![two])).await.unwrap();
        assert_eq!((fit.attrs[0].values.clone(), removed), (vec!["2065".to_string()], vec!["Характеристики: Марка телефона".to_string()]));
        let years = crate::olx::attrs::AttrFilter { key: "filter_float_motor_year".into(), from: Some(2020.0), to: Some(2010.0), ..Default::default() };
        core.store.replace_categories("olx.kz", &[c(108, None, "Легковые")]).unwrap();
        let (fit, removed) = core.fit_filters("olx.kz", &in_categories(&[108], vec![years])).await.unwrap();
        assert!(fit.attrs.is_empty() && removed.len() == 1, "what saving would refuse is not kept: {removed:?}");
        core.store.replace_categories("olx.kz", &[c(1, None, "Недвижимость"), c(38, None, "Компьютеры")]).unwrap();
        let good = full(&[38], vec![]);
        assert_eq!(core.fit_filters("olx.kz", &good).await.unwrap(), (good, vec![]));

        let shop = choice("shop:manufacturerName", &["Acme"], PHONES);
        let (fit, removed) = core.fit_filters("kaspi.kz", &full(&[PHONES], vec![shop.clone()])).await.unwrap();
        assert_eq!(fit, in_categories(&[PHONES], vec![shop.clone()]));
        assert_eq!(removed, ["весь регион", "Состояние", "Обмен", "Продавец", "Опубликовано"]);
        core.search_options("kaspi.kz", &[PHONES], false).await.unwrap();
        let (fit, removed) = core.fit_filters("kaspi.kz", &in_categories(&[2], vec![shop])).await.unwrap();
        assert!(fit.attrs.is_empty() && removed.len() == 1 && removed[0].starts_with("Характеристики: "), "{removed:?}");

        let (fit, removed) = core.fit_filters(KL, &full(&[268], vec![])).await.unwrap();
        assert_eq!((fit.seller.is_some(), fit.published_within_h, fit.region_id, fit.states.len()), (true, Some(24), None, 0));
        assert_eq!(removed, ["весь регион", "Состояние", "Обмен"]);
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
        {
            // a refresh that finds no filters on the page keeps the stored ones
            let _empty = Mock::given(path("/elektronika/noutbuki/")).respond_with(nuxt("{pinia:{}}")).with_priority(1).expect(1).mount_as_scoped(&srv).await;
            assert_eq!(core.search_options(KL, &[268], true).await.unwrap()["attrs"][0]["key"], "filter_enum_k143");
            assert_eq!(core.store.filter_catalog_load(KL).unwrap().unwrap().1.len(), 1);
        }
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
        let online = crate::datadir::env_os("OFFLINE").is_none();
        assert_eq!(core.enrich(&format!("{KL}:1")).await.unwrap(), online);
        assert!(!core.enrich(&format!("{KL}:1")).await.unwrap());
        assert!(!core.enrich("olx.pl:1").await.unwrap());
    }
}
