//! Qt Quick front-end via Qt Bridge for Rust. All state lives in `Core`; the QML side
//! pulls a JSON snapshot whenever `state_changed` fires. Ids travel as strings
//! (chat/bot ids exceed 32 bits).
use crate::core::{Core, SearchInput};
use qtbridge::{QApp, QmlObject, qobject};
use std::future::Future;
use std::sync::{Arc, OnceLock};
use tokio::runtime::Runtime;

static CORE: OnceLock<Arc<Core>> = OnceLock::new();
static RT: OnceLock<Runtime> = OnceLock::new();

pub struct Backend {
    core: Arc<Core>,
    /// Operations running in the background (drives the busy indicator).
    busy: i32,
}

impl Default for Backend {
    fn default() -> Self {
        Self { core: CORE.get().expect("core initialised in gui::run").clone(), busy: 0 }
    }
}

/// Shared engine for QML objects that are created by the QML engine itself (models).
pub(crate) fn core() -> Arc<Core> {
    CORE.get().expect("core initialised in gui::run").clone()
}

pub(crate) fn rt() -> &'static Runtime {
    RT.get().expect("runtime initialised in gui::run")
}

#[qobject(Singleton)]
impl Backend {
    qproperty!("busy", Read = get_busy, Notify = busy_changed);
    pub fn get_busy(&self) -> i32 {
        self.busy
    }
    #[qsignal]
    fn busy_changed(&mut self);
    fn bump_busy(&mut self, d: i32) {
        self.busy = (self.busy + d).max(0);
        self.busy_changed();
    }

    #[qsignal]
    fn state_changed(&mut self);
    /// Outcome of a bulk action: `action` + JSON (`ok`, `failed`, `summary`, `details`, `failures`, plus `text`/`urls` when the action produces them).
    #[qsignal]
    fn bulk_result(&mut self, action: String, json: String);
    /// Answer of an AI Setup Center action: `kind` = connection | model | benchmark | retry, `json` = report.
    #[qsignal]
    fn setup_result(&mut self, kind: String, json: String);
    #[qsignal]
    fn op_result(&mut self, op: String, ok: bool, message: String);
    /// Reference-data answer: kind = "cities" | "categories", json = list or error text.
    #[qsignal]
    fn refs_result(&mut self, kind: String, ok: bool, json: String);

    /// Hook the core's change events to the QML signal. Call once from Component.onCompleted.
    #[qslot]
    fn start(&self) {
        let mut rx = self.core.subscribe();
        let h = self.get_thread_handle();
        rt().spawn(async move {
            while let Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) = rx.recv().await {
                h.invoke_mut(|b| b.state_changed());
            }
        });
    }

    /// SVG path data of an interface icon as JSON (`{"d": "...", "fill": bool}`); empty for unknown names.
    #[qslot]
    fn icon(&self, name: String) -> String {
        crate::icons::json(&name)
    }
    /// All icon names (JSON array).
    #[qslot]
    fn icon_names(&self) -> String {
        serde_json::to_string(&crate::icons::names()).unwrap_or_default()
    }

    // ---- language ----
    /// `[{code, name}]` for the language selector.
    #[qslot]
    fn languages(&self) -> String {
        serde_json::to_string(&crate::i18n::LANGUAGES.iter().map(|(c, n)| serde_json::json!({"code": c, "name": n})).collect::<Vec<_>>()).unwrap_or_default()
    }
    /// Language code currently in use.
    #[qslot]
    fn language(&self) -> String {
        crate::i18n::lang().to_string()
    }
    /// Dictionary (`{russian text: translation}`) of a language for the QML `T()` function; `{}` for Russian.
    #[qslot]
    fn dictionary(&self, lang: String) -> String {
        crate::i18n::raw(&lang).unwrap_or("{}").to_string()
    }
    /// Switch the language of the whole program at runtime and remember it.
    #[qslot]
    fn set_language(&mut self, lang: String) {
        if !crate::i18n::supported(&lang) {
            return;
        }
        crate::i18n::set_lang(&lang);
        let _ = self.core.store.set_setting("ui.lang", &lang);
        self.core.notify_changed();
    }

    // ---- bulk actions on listings (keys = JSON array of "domain:id") ----
    fn spawn_bulk<F>(&self, action: &'static str, fut: F)
    where
        F: Future<Output = serde_json::Value> + Send + 'static,
    {
        let h = self.get_thread_handle();
        self.get_thread_handle().invoke_mut(|b| b.bump_busy(1));
        rt().spawn(async move {
            let v = fut.await;
            h.invoke_mut(move |b| {
                b.bump_busy(-1);
                b.bulk_result(action.to_string(), v.to_string());
                b.state_changed();
            });
        });
    }
    /// A quick database action off the GUI thread.
    fn bulk_db<F>(&self, action: &'static str, f: F)
    where
        F: FnOnce(&crate::store::Store) -> crate::bulk::Report + Send + 'static,
    {
        let store = self.core.store.clone();
        self.spawn_bulk(action, async move {
            let rep = tokio::task::spawn_blocking(move || f(&store)).await.unwrap_or_default();
            rep.to_json()
        });
    }
    #[qslot]
    fn bulk_favorite(&self, keys_json: String, on: bool) {
        let keys = parse_keys(&keys_json);
        self.bulk_db(if on { "favorite_add" } else { "favorite_remove" }, move |st| crate::bulk::set_favorite(st, &keys, on));
    }
    #[qslot]
    fn bulk_status(&self, keys_json: String, status: String) {
        let keys = parse_keys(&keys_json);
        self.bulk_db("status", move |st| crate::bulk::set_status(st, &keys, &status));
    }
    #[qslot]
    fn bulk_delete(&self, keys_json: String) {
        let keys = parse_keys(&keys_json);
        self.bulk_db("delete", move |st| crate::bulk::exclude(st, &keys));
    }
    /// Links of the listings for "copy links" / "open links" (answer comes through `bulk_result`).
    #[qslot]
    fn bulk_links(&self, keys_json: String, action: String) {
        let keys = parse_keys(&keys_json);
        let store = self.core.store.clone();
        let action: &'static str = if action == "open" { "open_links" } else { "copy_links" };
        self.spawn_bulk(action, async move {
            tokio::task::spawn_blocking(move || {
                let (links, rep) = crate::bulk::links(&store, &keys);
                let (keys, urls): (Vec<_>, Vec<_>) = links.into_iter().unzip();
                let mut v = rep.to_json();
                v["urls"] = serde_json::json!(urls);
                v["keys"] = serde_json::json!(keys);
                v
            })
            .await
            .unwrap_or_default()
        });
    }
    #[qslot]
    fn bulk_send_tg(&self, keys_json: String) {
        let keys = parse_keys(&keys_json);
        let c = self.core.clone();
        self.spawn_bulk("send_tg", async move { c.bulk_send_tg(&keys).await.to_json() });
    }
    /// Compare the listings, or return the report already saved for them (`force` = always ask the AI).
    #[qslot]
    fn bulk_compare(&self, keys_json: String, force: bool) {
        let keys = parse_keys(&keys_json);
        let store = self.core.store.clone();
        self.spawn_bulk("compare", async move {
            match crate::ai::compare::compare_or_saved(&store, &keys, force).await {
                Ok(report) => report.to_json(),
                Err(e) => serde_json::json!({"ok": 0, "failed": keys.len(), "summary": e.to_string(), "details": "", "failures": [], "text": ""}),
            }
        });
    }
    /// Saved comparison reports, newest first (JSON array).
    #[qslot]
    fn comparisons(&self) -> String {
        serde_json::to_string(&self.core.store.comparisons_list(200).unwrap_or_default()).unwrap_or_default()
    }
    /// One saved report as JSON, empty when it is gone. Never asks the AI.
    #[qslot]
    fn comparison(&self, id: String) -> String {
        let found = id.parse().ok().and_then(|id| crate::ai::compare::open_saved(&self.core.store, id).ok().flatten());
        found.map(|r| r.to_json().to_string()).unwrap_or_default()
    }
    #[qslot]
    fn comparison_delete(&mut self, id: String) {
        let Ok(id) = id.parse() else { return };
        if let Err(e) = self.core.store.comparison_delete(id) {
            tracing::warn!("comparison_delete {id}: {e}");
        }
        self.core.notify_changed();
    }
    /// Bring back every listing deleted from the lists.
    #[qslot]
    fn restore_excluded(&self) {
        self.bulk_db("restore", |st| {
            let mut rep = crate::bulk::Report::default();
            match st.restore_excluded() {
                Ok(n) => rep.ok = (0..n).map(|i| i.to_string()).collect(),
                Err(e) => rep.failed.push(("restore".into(), e.to_string())),
            }
            rep
        });
    }

    /// Version and data location for the «О программе» block (JSON).
    #[qslot]
    fn app_info(&self) -> String {
        serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "data_dir": crate::core::DATA_DIR.get().map(|p| p.display().to_string()).unwrap_or_default(),
            "excluded": self.core.store.excluded_count().unwrap_or(0),
        })
        .to_string()
    }

    /// Persistent UI settings (table widths, columns…). Empty string when unset.
    #[qslot]
    fn get_setting(&self, key: String) -> String {
        self.core.store.get_setting(&key).ok().flatten().unwrap_or_default()
    }
    #[qslot]
    fn set_setting(&self, key: String, value: String) {
        if let Err(e) = self.core.store.set_setting(&key, &value) {
            tracing::warn!("set_setting {key}: {e}");
        }
    }

    #[qslot]
    fn snapshot(&self) -> String {
        self.core.snapshot().to_string()
    }

    /// Run `fut` on the tokio runtime and report its outcome to QML via `op_result`.
    fn spawn_op<F>(&self, op: &'static str, fut: F)
    where
        F: Future<Output = anyhow::Result<String>> + Send + 'static,
    {
        let h = self.get_thread_handle();
        self.get_thread_handle().invoke_mut(|b| b.bump_busy(1));
        rt().spawn(async move {
            let (ok, msg) = match fut.await {
                Ok(m) => (true, m),
                Err(e) => (false, e.to_string()),
            };
            h.invoke_mut(move |b| {
                b.bump_busy(-1);
                b.op_result(op.to_string(), ok, msg);
                b.state_changed();
            });
        });
    }

    /// Like `spawn_op`, but the payload (JSON) goes to the `refs_result` signal.
    fn spawn_refs<F>(&self, kind: &'static str, fut: F)
    where
        F: Future<Output = anyhow::Result<String>> + Send + 'static,
    {
        let h = self.get_thread_handle();
        self.get_thread_handle().invoke_mut(|b| b.bump_busy(1));
        rt().spawn(async move {
            let (ok, payload) = match fut.await {
                Ok(m) => (true, m),
                Err(e) => (false, e.to_string()),
            };
            h.invoke_mut(move |b| {
                b.bump_busy(-1);
                b.refs_result(kind.to_string(), ok, payload)
            });
        });
    }

    fn sync_op(&mut self, op: &'static str, r: anyhow::Result<()>) {
        self.core.notify_changed();
        match r {
            Ok(()) => self.op_result(op.into(), true, String::new()),
            Err(e) => self.op_result(op.into(), false, e.to_string()),
        }
    }

    // ---- category attributes (brand, model, year…) ----
    /// Attribute definitions valid for the given categories: JSON `[FilterDef]` through `refs_result("attributes")`.
    #[qslot]
    fn load_attributes(&self, domain: String, categories_json: String, refresh: bool) {
        let c = self.core.clone();
        self.spawn_refs("attributes", async move {
            let ids: Vec<i64> = serde_json::from_str(&categories_json)?;
            Ok(c.search_options(&domain, &ids, refresh).await?.to_string())
        });
    }

    // ---- reference data ----
    #[qslot]
    fn find_cities(&self, domain: String, text: String) {
        let c = self.core.clone();
        self.spawn_refs("cities", async move { Ok(serde_json::to_string(&c.find_cities(&domain, text.trim()).await?)?) });
    }
    #[qslot]
    fn load_categories(&self, domain: String, refresh: bool) {
        let c = self.core.clone();
        self.spawn_refs("categories", async move { Ok(serde_json::to_string(&c.categories(&domain, refresh).await?)?) });
    }

    #[qslot]
    fn expand_category(&self, domain: String, id: String) {
        let c = self.core.clone();
        self.spawn_refs("categories", async move { Ok(serde_json::to_string(&c.expand_category(&domain, id.parse()?).await?)?) });
    }

    // ---- images (optional) ----
    #[qslot]
    fn save_image_settings(&mut self, json: String) {
        let r = serde_json::from_str::<crate::images::ImageSettings>(&json).map_err(anyhow::Error::from).and_then(|s| s.save(&self.core.store));
        self.sync_op("image_settings", r);
    }

    // ---- favourites and notification settings ----
    #[qslot]
    fn toggle_favorite(&mut self, keys_json: String) {
        let keys: Vec<String> = serde_json::from_str(&keys_json).unwrap_or_default();
        let r = keys.iter().try_for_each(|k| match k.rsplit_once(':').and_then(|(d, i)| Some((d, i.parse::<i64>().ok()?))) {
            Some((d, i)) => self.core.store.fav_toggle(d, i).map(|_| ()),
            None => Ok(()),
        });
        self.sync_op("favorite", r);
    }
    #[qslot]
    fn save_notify_settings(&mut self, json: String) {
        let r = serde_json::from_str::<crate::notify::NotifySettings>(&json).map_err(anyhow::Error::from).and_then(|s| s.save(&self.core.store));
        self.sync_op("notify_settings", r);
    }

    // ---- AI ----
    #[qslot]
    fn save_ai_settings(&mut self, json: String) {
        let r = serde_json::from_str::<crate::ai::AiSettings>(&json).map_err(anyhow::Error::from).and_then(|s| s.save(&self.core.store));
        self.core.refresh_secrets();
        self.sync_op("ai_settings", r);
    }

    /// Run `fut` in the background and deliver its JSON to `setup_result(kind, …)`.
    fn spawn_setup<F>(&self, kind: &'static str, fut: F)
    where
        F: Future<Output = serde_json::Value> + Send + 'static,
    {
        let h = self.get_thread_handle();
        self.get_thread_handle().invoke_mut(|b| b.bump_busy(1));
        rt().spawn(async move {
            let v = fut.await;
            h.invoke_mut(move |b| {
                b.bump_busy(-1);
                b.setup_result(kind.to_string(), v.to_string());
                b.state_changed();
            });
        });
    }
    fn settings_from(json: &str) -> Result<crate::ai::AiSettings, serde_json::Value> {
        serde_json::from_str::<crate::ai::AiSettings>(json).map(|s| s.sanitized()).map_err(|e| serde_json::json!({"ok": false, "message": e.to_string()}))
    }
    /// Test the provider with the settings currently in the form (saved or not). Lists models / MCP tools.
    #[qslot]
    fn ai_test_connection(&self, json: String) {
        let c = self.core.clone();
        self.spawn_setup("connection", async move {
            c.refresh_secrets();
            match Self::settings_from(&json) {
                Ok(s) => serde_json::to_value(crate::ai::setup::test_connection(&s).await).unwrap_or_default(),
                Err(v) => v,
            }
        });
    }
    /// One test request of the sample listing to the model (answer format is validated).
    #[qslot]
    fn ai_test_model(&self, json: String) {
        let c = self.core.clone();
        self.spawn_setup("model", async move {
            match Self::settings_from(&json) {
                Ok(s) => serde_json::to_value(crate::ai::setup::test_model(&c.store, &s, "test").await).unwrap_or_default(),
                Err(v) => v,
            }
        });
    }
    /// Run the same sample listing through several models (`models_json` = JSON array of names).
    #[qslot]
    fn ai_benchmark(&self, json: String, models_json: String) {
        let c = self.core.clone();
        self.spawn_setup("benchmark", async move {
            let models: Vec<String> = serde_json::from_str(&models_json).unwrap_or_default();
            match Self::settings_from(&json) {
                Ok(s) => serde_json::json!({"rows": crate::ai::setup::benchmark(&c.store, &s, &models).await}),
                Err(v) => v,
            }
        });
    }
    #[qslot]
    fn ai_capabilities(&self, provider: String) -> String {
        crate::ai::AiSettings::capabilities(&provider).to_string()
    }
    #[qslot]
    fn ai_default_prompt(&self) -> String {
        crate::ai::with_language(crate::ai::SYSTEM_PROMPT, crate::i18n::lang())
    }
    /// Is the saved configuration fully local? (badge in the AI tab)
    #[qslot]
    fn ai_is_local(&self, json: String) -> bool {
        Self::settings_from(&json).map(|s| s.is_local()).unwrap_or(false)
    }
    #[qslot]
    fn ai_profiles(&self) -> String {
        serde_json::to_string(&crate::ai::setup::profile_list(&self.core.store)).unwrap_or_default()
    }
    #[qslot]
    fn ai_profile_save(&mut self, name: String) {
        let r = crate::ai::setup::profile_save(&self.core.store, &name);
        self.sync_op("ai_profile", r);
    }
    #[qslot]
    fn ai_profile_activate(&mut self, name: String) {
        let r = crate::ai::setup::profile_activate(&self.core.store, &name);
        self.core.refresh_secrets();
        self.sync_op("ai_settings", r);
    }
    #[qslot]
    fn ai_profile_delete(&mut self, name: String) {
        let r = crate::ai::setup::profile_delete(&self.core.store, &name);
        self.sync_op("ai_profile", r);
    }
    #[qslot]
    fn ai_stats(&self) -> String {
        self.core.store.ai_usage_stats().map(|v| v.to_string()).unwrap_or_default()
    }
    #[qslot]
    fn ai_stats_clear(&mut self) {
        let r = self.core.store.ai_usage_clear().map(|_| ());
        self.sync_op("ai_stats", r);
    }
    /// The built-in model catalog (families, example names, notes) as JSON.
    #[qslot]
    fn ai_catalog(&self) -> String {
        include_str!("../assets/ai_models.json").to_string()
    }
    /// The built-in help (topics in Russian; the GUI translates them with the dictionary).
    #[qslot]
    fn help_topics(&self) -> String {
        include_str!("../assets/help.json").to_string()
    }

    // ---- diagnostics ----
    /// History as JSON: `category` = api | mcp | telegram | "" (all).
    #[qslot]
    fn diag_list(&self, category: String) -> String {
        let cat = (!category.is_empty()).then_some(category.as_str());
        serde_json::to_string(&self.core.store.diag_list(cat, 200).unwrap_or_default()).unwrap_or_default()
    }
    /// Plain-text report without secrets: one event (`id` > 0) or the whole filtered history.
    #[qslot]
    fn diag_report(&self, category: String, id: String) -> String {
        let events = match id.parse::<i64>().ok().filter(|i| *i > 0) {
            Some(i) => self.core.store.diag_get(i).ok().flatten().into_iter().collect(),
            None => self.core.store.diag_list((!category.is_empty()).then_some(category.as_str()), 200).unwrap_or_default(),
        };
        crate::diag::report_text(&events)
    }
    #[qslot]
    fn diag_clear(&mut self) {
        let r = self.core.store.diag_clear().map(|_| ());
        self.sync_op("diag", r);
    }
    /// Repeat the check behind an event: AI / MCP → connection test, Telegram → ask every bot "who are you".
    #[qslot]
    fn diag_retry(&self, category: String) {
        let c = self.core.clone();
        self.spawn_setup("retry", async move {
            let (ok, message) = c.diag_retry(&category).await;
            serde_json::json!({"ok": ok, "message": message})
        });
    }
    #[qslot]
    fn test_ai(&self) {
        let c = self.core.clone();
        self.spawn_op("test_ai", async move { c.test_ai().await });
    }
    #[qslot]
    fn analyze_keys(&mut self, keys_json: String) {
        let keys: Vec<String> = serde_json::from_str(&keys_json).unwrap_or_default();
        match self.core.analyze_keys(&keys) {
            Ok(n) => self.op_result("analyze".into(), true, crate::i18n::trf("В очередь AI поставлено объявлений: {0}", &[&n])),
            Err(e) => self.op_result("analyze".into(), false, e.to_string()),
        }
    }
    #[qslot]
    fn ai_retry_failed(&mut self) {
        let r = self.core.store.ai_retry_failed().map(|_| ());
        self.core.ai.wake();
        self.sync_op("ai_queue", r);
    }
    #[qslot]
    fn ai_clear_failed(&mut self) {
        let r = self.core.store.ai_clear_failed().map(|_| ());
        self.sync_op("ai_queue", r);
    }

    // ---- bots ----
    #[qslot]
    fn add_bot(&self, token: String) {
        let c = self.core.clone();
        self.spawn_op("add_bot", async move { c.add_bot(&token).await });
    }
    #[qslot]
    fn set_bot_enabled(&mut self, id: String, on: bool) {
        let r = id.parse().map_err(anyhow::Error::from).and_then(|id| self.core.store.set_bot_enabled(id, on));
        self.sync_op("bot", r);
    }
    #[qslot]
    fn delete_bot(&mut self, id: String) {
        let r = id.parse().map_err(anyhow::Error::from).and_then(|id| self.core.store.delete_bot(id));
        self.sync_op("bot", r);
    }

    // ---- chats ----
    #[qslot]
    fn add_chat(&self, bot_id: String, chat_id: String) {
        let c = self.core.clone();
        self.spawn_op("add_chat", async move {
            let (b, ch) = (bot_id.trim().parse()?, chat_id.trim().parse()?);
            c.add_chat(b, ch).await?;
            Ok(crate::i18n::tr("Чат добавлен"))
        });
    }
    #[qslot]
    fn approve_target(&mut self, id: String, ok: bool) {
        let r = id.parse().map_err(anyhow::Error::from).and_then(|id| self.core.store.approve_target(id, ok));
        self.sync_op("chat", r);
    }
    #[qslot]
    fn delete_target(&mut self, id: String) {
        let r = id.parse().map_err(anyhow::Error::from).and_then(|id| self.core.store.delete_target(id));
        self.sync_op("chat", r);
    }
    #[qslot]
    fn test_target(&self, id: String) {
        let c = self.core.clone();
        self.spawn_op("test", async move {
            c.test_target(id.parse()?).await?;
            Ok(crate::i18n::tr("Тестовое сообщение отправлено"))
        });
    }

    // ---- searches ----
    #[qslot]
    fn save_search(&self, json: String) {
        let c = self.core.clone();
        self.spawn_op("save_search", async move {
            let input: SearchInput = serde_json::from_str(&json)?;
            let id = c.save_search(input).await?;
            Ok(crate::i18n::trf("Поиск №{0} сохранён", &[&id]))
        });
    }
    #[qslot]
    fn set_search_active(&mut self, id: String, on: bool) {
        let r = id.parse().map_err(anyhow::Error::from).and_then(|id| self.core.store.set_search_active(id, on));
        self.sync_op("search", r);
    }
    #[qslot]
    fn delete_search(&mut self, id: String) {
        let r = id.parse().map_err(anyhow::Error::from).and_then(|id| self.core.store.delete_search(id));
        self.sync_op("search", r);
    }
    #[qslot]
    fn load_more(&self, id: String, pages: i32) {
        let c = self.core.clone();
        self.spawn_op("load_more", async move { c.load_more(id.parse()?, pages.into()).await });
    }
    /// Counts of listings and reviews of the given searches (JSON list of ids, empty = all).
    #[qslot]
    fn figures(&self, ids_json: String) -> String {
        let ids: Vec<i64> = serde_json::from_str(&ids_json).unwrap_or_default();
        self.core.figures(&ids).map(|v| v.to_string()).unwrap_or_else(|e| {
            tracing::warn!("figures: {e}");
            "{}".into()
        })
    }
    /// The requests a search (as in `save_search`) would make: `{phrases, requests, count, max, error}`.
    #[qslot]
    fn search_plan(&self, json: String) -> String {
        match serde_json::from_str::<SearchInput>(&json) {
            Ok(i) => self.core.plan(&i).to_string(),
            Err(e) => serde_json::json!({"phrases": [], "requests": [], "count": 0, "max": crate::filters::MAX_COMBOS, "error": e.to_string()}).to_string(),
        }
    }
    // ---- analysis of up to 20 listings ----
    /// `refs_result("batch_started")` with `{"id": …}`.
    #[qslot]
    fn batch_start(&self, keys_json: String, force: bool) {
        let c = self.core.clone();
        self.spawn_refs("batch_started", async move {
            let id = c.store.batch_start(&serde_json::from_str::<Vec<String>>(&keys_json)?, "", force)?;
            c.ai.wake();
            Ok(serde_json::json!({"id": id}).to_string())
        });
    }
    /// Progress and results: `refs_result("batch")`, see [`crate::ai::batch`].
    #[qslot]
    fn batch_status(&self, id: String) {
        let store = self.core.store.clone();
        self.spawn_refs("batch", async move {
            let id = id.parse()?;
            Ok(tokio::task::spawn_blocking(move || store.batch_status(id)).await??.to_string())
        });
    }
    /// `what` = cancel, retry or delete.
    #[qslot]
    fn batch_action(&mut self, id: String, what: String) {
        let store = &self.core.store;
        let r = id.parse::<i64>().map_err(anyhow::Error::from).and_then(|id| match what.as_str() {
            "cancel" => store.batch_cancel(id).map(|_| ()),
            "retry" => store.batch_retry_failed(id).map(|_| ()),
            "delete" => store.batch_delete(id).map(|_| ()),
            w => {
                tracing::warn!("batch: unknown action {w}");
                Ok(())
            }
        });
        self.core.ai.wake();
        self.sync_op("batch", r);
    }
    /// The latest batches, JSON list.
    #[qslot]
    fn batches(&self) -> String {
        serde_json::to_string(&self.core.store.batches(30).unwrap_or_default()).unwrap_or_default()
    }

    /// Prices of the chosen listings (`{"keys": […]}`) or of whole searches (`{"searches": […]}`, empty = all):
    /// `refs_result("market")` with [`crate::sml::market::Overview`].
    #[qslot]
    fn market(&self, request_json: String) {
        #[derive(serde::Deserialize, Default)]
        #[serde(default)]
        struct Request {
            searches: Vec<i64>,
            keys: Vec<String>,
        }
        let c = self.core.clone();
        self.spawn_refs("market", async move {
            let r: Request = serde_json::from_str(&request_json)?;
            Ok(c.market(r.searches, r.keys).await?.to_string())
        });
    }
    /// The real estate window: `refs_result("realty")` with [`crate::realty::overview::Overview`].
    #[qslot]
    fn realty_overview(&self, request_json: String) {
        let c = self.core.clone();
        self.spawn_refs("realty", async move {
            let req: crate::realty::overview::Request = if request_json.trim().is_empty() { Default::default() } else { serde_json::from_str(&request_json)? };
            // thousands of estimates: not on the async threads
            Ok(serde_json::to_string(&tokio::task::spawn_blocking(move || c.realty_overview(&req)).await??)?)
        });
    }
    /// The local photo model: on/off, address, model. Only an address of this computer is accepted.
    #[qslot]
    fn save_photo_settings(&mut self, json: String) {
        let r = serde_json::from_str::<crate::realty::photos::PhotoSettings>(&json).map_err(anyhow::Error::from).and_then(|s| s.save(&self.core.store));
        self.sync_op("image_settings", r);
    }
    /// The condition of a flat from its photos: `refs_result("photo_rating")` with `{key, rating}` or `{key, error}`.
    #[qslot]
    fn rate_photos(&self, key: String) {
        let c = self.core.clone();
        self.spawn_refs("photo_rating", async move {
            Ok(match c.rate_photos(&key).await {
                Ok(r) => serde_json::json!({"key": key, "rating": r}),
                Err(e) => serde_json::json!({"key": key, "error": e.to_string()}),
            }
            .to_string())
        });
    }
    /// A question about one listing: `refs_result("ask")` with `{key, question, answer}` or `{key, question, error}`.
    /// `earlier` = JSON list of `{question, answer}` already in the card.
    #[qslot]
    fn ask_ai(&self, key: String, question: String, earlier: String) {
        let c = self.core.clone();
        self.spawn_refs("ask", async move {
            let earlier: Vec<crate::ai::ask::Earlier> = serde_json::from_str(&earlier).unwrap_or_default();
            Ok(match crate::ai::ask::ask(&c.store, &key, &question, &earlier).await {
                Ok(a) => serde_json::json!({"key": key, "question": question, "answer": a}),
                Err(e) => serde_json::json!({"key": key, "question": question, "error": e.to_string()}),
            }
            .to_string())
        });
    }
    /// Creates the reference search of a city: `refs_result("realty_reference")` with `{id}`.
    #[qslot]
    fn realty_reference(&self, property: String, deal: String, city: String) {
        let c = self.core.clone();
        self.spawn_refs("realty_reference", async move {
            let id = c.create_reference_search(&property, &deal, &city).await?;
            Ok(serde_json::json!({"id": id}).to_string())
        });
    }
    /// Filters without what the marketplace or the chosen categories do not have:
    /// `refs_result("fit_filters")` with `{filters, removed: [names]}`.
    #[qslot]
    fn fit_filters(&self, domain: String, filters_json: String) {
        let c = self.core.clone();
        self.spawn_refs("fit_filters", async move {
            let (filters, removed) = c.fit_filters(&domain, &serde_json::from_str(&filters_json)?).await?;
            Ok(serde_json::json!({"domain": domain, "filters": filters, "removed": removed}).to_string())
        });
    }
    /// The user opened these listings (card or link).
    #[qslot]
    fn mark_viewed(&self, keys_json: String) {
        for key in serde_json::from_str::<Vec<String>>(&keys_json).unwrap_or_default() {
            if let Err(e) = crate::bulk::parse_key(&key).and_then(|(d, id)| self.core.store.mark_viewed(d, id)) {
                tracing::warn!("viewed {key}: {e}");
            }
        }
        self.core.notify_changed();
    }
    /// Part of a Kaspi Shop card: `what` = product, reviews, offers, more_offers. The answer comes as
    /// `refs_result(what)` with `{key, …}` or `{key, error}`, so that a card can tell whose answer it is.
    #[qslot]
    fn shop_part(&self, key: String, what: String, refresh: bool) {
        let c = self.core.clone();
        let kind = match what.as_str() {
            "product" => "product",
            "reviews" => "reviews",
            _ => "offers",
        };
        self.spawn_refs(kind, async move {
            let r = match what.as_str() {
                "product" => c.product(&key, refresh).await,
                "reviews" => c.reviews(&key, refresh).await,
                w => c.offers(&key, w == "more_offers", refresh).await,
            };
            Ok(r.unwrap_or_else(|e| serde_json::json!({"key": key, "error": e.to_string()})).to_string())
        });
    }
    /// Similar listings and the usual price: `refs_result("similar")`.
    #[qslot]
    fn similar(&self, key: String) {
        let c = self.core.clone();
        self.spawn_refs("similar", async move { Ok(c.similar(&key).await?.to_string()) });
    }
    #[qslot]
    fn run_search(&self, id: String) {
        let c = self.core.clone();
        self.spawn_op("run", async move {
            let id = id.parse()?;
            let n = c.run_search(id).await?;
            let done = crate::i18n::trf("Проверка завершена, отправлено уведомлений: {0}", &[&n]);
            // the first pages are checked, the rest of the list is still being read
            let loading = c.store.search(id)?.is_some_and(|s| c.store.load_progress(&s).is_ok_and(|p| p.state == "loading"));
            Ok(if loading { format!("{done}. {}", crate::i18n::tr("Загрузка продолжается в фоне")) } else { done })
        });
    }
}

fn parse_keys(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}

/// A usable scale factor from the saved setting (garbage and absurd values are ignored).
pub(crate) fn scale_from_setting(v: Option<&str>) -> Option<f64> {
    v?.trim().parse::<f64>().ok().filter(|v| (0.5..=3.0).contains(v))
}

/// `ui.scale` (saved in the settings tab) → `QT_SCALE_FACTOR`, unless the user already set it.
fn apply_saved_scale(core: &Core) {
    if std::env::var_os("QT_SCALE_FACTOR").is_some() {
        return;
    }
    if let Some(v) = scale_from_setting(core.store.get_setting("ui.scale").ok().flatten().as_deref()) {
        // SAFETY: called first thing in `run`, before the runtime or any Qt thread exists.
        unsafe { std::env::set_var("QT_SCALE_FACTOR", v.to_string()) };
    }
}

pub fn run(core: Arc<Core>) {
    apply_saved_scale(&core);
    let runtime = Runtime::new().expect("tokio runtime");
    {
        let _g = runtime.enter();
        core.start();
    }
    let _ = RT.set(runtime);
    let _ = CORE.set(core);
    QApp::new().register::<Backend>().register::<crate::gui_table::ListingsModel>().load_qml(include_bytes!("Main.qml")).run();
}

#[cfg(test)]
mod tests {
    use super::scale_from_setting;

    #[test]
    fn saved_scale_is_validated() {
        assert_eq!(scale_from_setting(Some("1.25")), Some(1.25));
        assert_eq!(scale_from_setting(Some(" 2 ")), Some(2.0));
        for bad in [None, Some(""), Some("big"), Some("0.1"), Some("9"), Some("NaN"), Some("-1")] {
            assert_eq!(scale_from_setting(bad), None, "{bad:?}");
        }
    }
}
