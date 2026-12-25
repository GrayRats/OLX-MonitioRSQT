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
                let (urls, rep) = crate::bulk::urls(&store, &keys);
                let mut v = rep.to_json();
                v["urls"] = serde_json::json!(urls);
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
    #[qslot]
    fn bulk_compare(&self, keys_json: String) {
        let keys = parse_keys(&keys_json);
        let store = self.core.store.clone();
        self.spawn_bulk("compare", async move {
            match crate::ai::compare::compare(&store, &keys).await {
                Ok(text) => serde_json::json!({"ok": keys.len(), "failed": 0, "summary": crate::i18n::tr("Сравнение готово"), "details": "", "failures": [], "text": text}),
                Err(e) => serde_json::json!({"ok": 0, "failed": keys.len(), "summary": e.to_string(), "details": "", "failures": [], "text": ""}),
            }
        });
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
        self.sync_op("ai_settings", r);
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
    fn run_search(&self, id: String) {
        let c = self.core.clone();
        self.spawn_op("run", async move {
            let n = c.run_search(id.parse()?).await?;
            Ok(crate::i18n::trf("Проверка завершена, отправлено уведомлений: {0}", &[&n]))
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
