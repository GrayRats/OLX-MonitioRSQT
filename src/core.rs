//! Engine: scheduler, per-bot Telegram pollers, delivery. UI-agnostic (GUI and --headless share it).
use anyhow::{anyhow, bail, Result};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, Mutex};
use tokio::task::JoinHandle;

use crate::filters::{self, Filters};
use crate::olx::{valid_domain, Listing, OlxClient};
use crate::store::{Pending, Search, Store};
use crate::telegram::{bot_id_from_token, escape_html, SendError, Telegram};

pub const SEED_MAX: u32 = 100;

pub struct Core {
    pub ai: Arc<crate::ai::analyzer::Engine>,
    pub store: Arc<Store>,
    pub olx: OlxClient,
    pub tg: Telegram,
    changed: broadcast::Sender<()>,
    pollers: Mutex<HashMap<i64, (String, JoinHandle<()>)>>,
    running: Mutex<()>,
}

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
        let (changed, _) = broadcast::channel(16);
        let store = Arc::new(store);
        let tx = changed.clone();
        let ai = crate::ai::analyzer::Engine::new(
            store.clone(),
            Arc::new(crate::ai::provider::build),
            Arc::new(move || {
                let _ = tx.send(());
            }),
        );
        Arc::new(Self { ai, store, olx, tg, changed, pollers: Mutex::new(HashMap::new()), running: Mutex::new(()) })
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
        tokio::spawn(async move { ai.run().await });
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
        let Some(s) = self.store.search(id)? else { bail!("search {id} not found") };
        let res = self.run_search_inner(&s).await;
        self.store.mark_run(id, res.as_ref().err().map(|e| e.to_string()).as_deref())?;
        if let Err(e) = &res {
            tracing::warn!("search {} ({}): {e}", s.id, s.name);
        }
        self.notify_changed();
        res
    }

    async fn run_search_inner(&self, s: &Search) -> Result<usize> {
        let queries = filters::build_queries(s)?;
        let now = chrono::Utc::now();
        if s.seeded_at.is_none() {
            let mut pages = vec![];
            for q in &queries {
                pages.push(self.olx.search_many(q, SEED_MAX).await?);
            }
            let items = filters::apply_client(filters::merge_unique(pages), &s.filters, &s.exclude, now);
            self.store.seed(s.id, &items)?;
            tracing::info!("search {} seeded with {} listings (silent)", s.id, items.len());
            return Ok(0);
        }
        let mut pages = vec![];
        for (i, q) in queries.iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(700)).await;
            }
            pages.push(self.olx.search(q, 0, 50).await?);
        }
        let items = filters::apply_client(filters::merge_unique(pages), &s.filters, &s.exclude, now);
        let pending = self.store.diff(s, &items)?;
        self.enqueue_ai(s, &pending);
        self.deliver(s, pending).await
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
        let Some(tid) = s.target_id else { bail!("no Telegram chat assigned: {} alert(s) waiting", pending.len()) };
        let Some(t) = self.store.target_by_id(tid)? else { bail!("assigned chat was removed") };
        if !t.approved {
            bail!("chat {} is not approved yet", t.chat_id);
        }
        let Some(token) = self.store.bot_token(t.bot_id)? else { bail!("bot was removed") };
        let mut sent = 0;
        // oldest first so the chat reads chronologically
        for p in pending.into_iter().rev() {
            match self.tg.send(&token, t.chat_id, &format_message(s, &p)).await {
                Ok(()) => {
                    self.store.mark_delivered(s.id, &p)?;
                    sent += 1;
                    tokio::time::sleep(Duration::from_millis(1100)).await;
                }
                Err(e) => bail!("Telegram send failed after {sent} message(s): {e}"),
            }
        }
        Ok(sent)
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
                            continue;
                        }
                        if let Some(reply) = crate::bot::handle(&self, bot_id, &u).await
                            && let Err(e) = self.tg.send(&token, u.chat_id, &reply).await
                        {
                            tracing::warn!("bot {bot_id}: reply failed: {e}");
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
            bail!("A bot token like 123456:ABC-DEF is required (a bare Bot ID cannot send messages). Get it from @BotFather.")
        };
        let me = self.tg.get_me(token).await?;
        if me.id != id {
            bail!("token does not match bot id");
        }
        self.store.upsert_bot(me.id, &me.first_name, me.username.as_deref(), token)?;
        self.notify_changed();
        Ok(format!("Bot @{} (ID {}) added", me.username.unwrap_or_default(), me.id))
    }

    pub async fn add_chat(&self, bot_id: i64, chat_id: i64) -> Result<i64> {
        let id = self.store.add_target(bot_id, chat_id, "", true)?;
        self.notify_changed();
        Ok(id)
    }

    pub async fn test_target(&self, target_id: i64) -> Result<()> {
        let t = self.store.target_by_id(target_id)?.ok_or_else(|| anyhow!("chat not found"))?;
        let token = self.store.bot_token(t.bot_id)?.ok_or_else(|| anyhow!("bot not found"))?;
        self.tg.send(&token, t.chat_id, "✅ <b>OLX Radar</b>: test message").await.map_err(|e: SendError| anyhow!("{e}"))
    }

    pub async fn save_search(&self, i: SearchInput) -> Result<i64> {
        if !valid_domain(&i.domain) {
            bail!("unsupported domain {} (supported: {})", i.domain, crate::olx::domains().join(", "));
        }
        let mut filters = i.filters.clone();
        // ids from another marketplace must never leak into this one
        for c in &filters.cities {
            if !self.store.city_known(&i.domain, c.id)? && !self.store.city_in_use(&i.domain, c.id)? {
                bail!("city {} ({}) is unknown for {}", c.name, c.id, i.domain);
            }
        }
        if self.store.categories_loaded(&i.domain)? {
            for c in &filters.categories {
                if !self.store.category_known(&i.domain, c.id)? {
                    bail!("category {} ({}) is unknown for {}", c.name, c.id, i.domain);
                }
            }
        }
        filters.states.retain(|s| s == "new" || s == "used");
        if i.query.trim().is_empty() {
            bail!("query is empty");
        }
        let (mut city_id, mut city_name) = (None, None);
        if !i.city.trim().is_empty() {
            match self.olx.lookup_city(&i.domain, i.city.trim()).await? {
                Some(c) => {
                    self.store.save_cities(&i.domain, std::slice::from_ref(&c))?;
                    city_id = Some(c.id);
                    city_name = Some(c.name);
                }
                None => bail!("city '{}' not found on {}", i.city, i.domain),
            }
        }
        let s = Search {
            id: i.id,
            name: if i.name.trim().is_empty() { i.query.trim().to_string() } else { i.name.trim().to_string() },
            domain: i.domain,
            query: i.query.trim().to_string(),
            min_price: i.min_price,
            max_price: i.max_price,
            city_id,
            city_name,
            distance: if city_id.is_some() { i.distance } else { None },
            sort: if i.sort.is_empty() { "newest".into() } else { i.sort },
            exclude: i.exclude,
            interval_s: i.interval_s.unwrap_or(300),
            notify_drops: i.notify_drops,
            active: true,
            target_id: i.target_id,
            filters,
            ..Default::default()
        };
        let id = if s.id > 0 {
            self.store.update_search(&s)?;
            s.id
        } else {
            self.store.add_search(&s)?
        };
        self.notify_changed();
        Ok(id)
    }

    // ---------------- reference data ----------------
    /// City suggestions: live lookup (cached for later), falling back to the local cache offline.
    pub async fn find_cities(&self, domain: &str, text: &str) -> Result<Vec<crate::olx::City>> {
        if !valid_domain(domain) {
            bail!("unsupported domain {domain}");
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
            bail!("unsupported domain {domain}");
        }
        if refresh || !self.store.categories_loaded(domain)? {
            let tree = self.olx.fetch_categories(domain).await?;
            self.store.replace_categories(domain, &tree)?;
        }
        self.store.categories(domain, None)
    }

    /// Load the children of one category (deeper levels are fetched on demand) and merge them
    /// into the cached tree.
    pub async fn expand_category(&self, domain: &str, id: i64) -> Result<Vec<crate::olx::Category>> {
        if !valid_domain(domain) {
            bail!("unsupported domain {domain}");
        }
        if !self.store.category_known(domain, id)? {
            bail!("category {id} is unknown for {domain}");
        }
        let fetched = self.olx.fetch_subtree(domain, id).await?;
        let merged = crate::olx::refs::merge_tree(self.store.categories(domain, None)?, fetched);
        self.store.replace_categories(domain, &merged)?;
        self.store.categories(domain, None)
    }

    /// Settings, queue counters and recent jobs for the AI tab.
    pub fn ai_state(&self) -> serde_json::Value {
        let (queued, running, failed) = self.store.ai_queue_counts().unwrap_or_default();
        json!({
            "settings": crate::ai::AiSettings::load(&self.store),
            "queued": queued, "running": running, "failed": failed,
            "jobs": self.store.ai_jobs(50).unwrap_or_default(),
        })
    }

    /// Manual analysis of selected listings (`domain:id` keys). Needs AI enabled and configured.
    pub fn analyze_keys(&self, keys: &[String]) -> Result<usize> {
        let s = crate::ai::AiSettings::load(&self.store);
        if !s.enabled {
            bail!("AI выключен: включите его на вкладке «AI»");
        }
        if !s.is_ready() {
            bail!("AI не настроен: укажите провайдера, модель и адрес");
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

    /// One analysis of a built-in sample ad to check the connection and the answer format (stores nothing).
    pub async fn test_ai(&self) -> Result<String> {
        let s = crate::ai::AiSettings::load(&self.store);
        let provider = crate::ai::provider::build(&s)?;
        let listing = json!({"title": "Тестовое объявление: велосипед горный, 21 скорость", "price": 15000, "currency": "KZT", "condition": "used",
            "description": "Продаю горный велосипед, пользовался два сезона. Небольшие царапины на раме. Самовывоз.", "city": "Алматы"});
        let req = crate::ai::build_request(listing);
        let raw = tokio::time::timeout(std::time::Duration::from_secs(s.timeout_s + 15), provider.analyze(&req)).await.map_err(|_| anyhow!("превышено время ожидания"))??;
        let a = crate::ai::scoring::validate(&raw, &provider.model(), &chrono::Utc::now().to_rfc3339())?;
        Ok(format!("Подключение работает: оценка тестового объявления {} — {}", a.score, crate::verdict::Verdict::from_score(a.score).label_ru()))
    }

    /// Full UI state as JSON (never contains bot tokens).
    pub fn snapshot(&self) -> serde_json::Value {
        json!({
            "bots": self.store.bots().unwrap_or_default(),
            "targets": self.store.targets().unwrap_or_default(),
            "searches": self.store.searches().unwrap_or_default(),
            "domains": crate::olx::domains(),
            "ai": self.ai_state(),
        })
    }
}

/// Exact name matches first, then prefix matches; duplicates (same id) removed.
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

fn price_str(p: Option<f64>, cur: Option<&str>) -> String {
    match p {
        Some(p) => format!("{} {}", if p.fract() == 0.0 { format!("{p:.0}") } else { format!("{p:.2}") }, cur.unwrap_or("")).trim().to_string(),
        None => "—".into(),
    }
}

pub fn format_message(s: &Search, p: &Pending) -> String {
    let l = &p.listing;
    let head = match p.old_price {
        Some(old) => format!("📉 <b>Цена снижена</b>: {} → <b>{}</b>", escape_html(&price_str(Some(old), l.currency.as_deref())), escape_html(&price_str(l.price, l.currency.as_deref()))),
        None => format!("🆕 <b>{}</b>", escape_html(&price_str(l.price, l.currency.as_deref()))),
    };
    let city = l.city.as_deref().map(|c| format!("\n📍 {}", escape_html(c))).unwrap_or_default();
    format!(
        "{head}\n<a href=\"{}\">{}</a>{city}\n<i>{}</i>",
        escape_html(&l.url).replace('"', "&quot;"),
        escape_html(&l.title),
        escape_html(&s.name)
    )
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
        let m = format_message(&s, &Pending { listing: listing(1, "<b>x</b>"), old_price: None });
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
        assert!(e.contains("unknown for olx.kz"), "{e}");
    }
}
