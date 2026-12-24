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
}

impl Default for Backend {
    fn default() -> Self {
        Self { core: CORE.get().expect("core initialised in gui::run").clone() }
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
    #[qsignal]
    fn state_changed(&mut self);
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
        rt().spawn(async move {
            let (ok, msg) = match fut.await {
                Ok(m) => (true, m),
                Err(e) => (false, e.to_string()),
            };
            h.invoke_mut(move |b| {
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
        rt().spawn(async move {
            let (ok, payload) = match fut.await {
                Ok(m) => (true, m),
                Err(e) => (false, e.to_string()),
            };
            h.invoke_mut(move |b| b.refs_result(kind.to_string(), ok, payload));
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
            Ok(n) => self.op_result("analyze".into(), true, format!("В очередь AI поставлено объявлений: {n}")),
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
            Ok("Chat added".into())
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
            Ok("Test message sent".into())
        });
    }

    // ---- searches ----
    #[qslot]
    fn save_search(&self, json: String) {
        let c = self.core.clone();
        self.spawn_op("save_search", async move {
            let input: SearchInput = serde_json::from_str(&json)?;
            let id = c.save_search(input).await?;
            Ok(format!("Search #{id} saved"))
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
            Ok(format!("Done, {n} alert(s) sent"))
        });
    }
}

pub fn run(core: Arc<Core>) {
    let runtime = Runtime::new().expect("tokio runtime");
    {
        let _g = runtime.enter();
        core.start();
    }
    let _ = RT.set(runtime);
    let _ = CORE.set(core);
    QApp::new().register::<Backend>().register::<crate::gui_table::ListingsModel>().load_qml(include_bytes!("Main.qml")).run();
}
