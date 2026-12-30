//! The analysis engine: takes jobs from the persistent queue, honours the cache, calls the provider
//! under a concurrency cap and a requests-per-minute limit, validates and stores the result.
//! It runs independently of monitoring and the GUI; any failure only affects the job at hand.
use super::{content_hash, provider::AiProvider, queue::Job, scoring, AiSettings};
use crate::store::Store;
use anyhow::{anyhow, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Notify, Semaphore};

pub type ProviderFactory = Arc<dyn Fn(&AiSettings) -> Result<Arc<dyn AiProvider>> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// New analysis stored with this score.
    Analyzed(i64),
    /// Same content and model as the stored analysis: no provider call.
    Cached,
    /// The listing disappeared from the database.
    Gone,
    /// The last attempt failed (why); nothing was stored.
    Failed(String),
}

/// A finished job, for whoever wants to react (Telegram follow-ups, on-demand answers).
#[derive(Debug, Clone)]
pub struct AiEvent {
    pub job: Job,
    pub outcome: Outcome,
}

pub struct Engine {
    store: Arc<Store>,
    factory: ProviderFactory,
    changed: Arc<dyn Fn() + Send + Sync>,
    events: std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<AiEvent>>>,
    wake: Notify,
    /// How long the loop sleeps when there is nothing to do.
    pub idle: Duration,
}

impl Engine {
    pub fn new(store: Arc<Store>, factory: ProviderFactory, changed: Arc<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Arc::new(Self { store, factory, changed, events: std::sync::Mutex::new(None), wake: Notify::new(), idle: Duration::from_secs(2) })
    }

    /// Receive an [`AiEvent`] after every successfully finished job.
    pub fn set_events(&self, tx: tokio::sync::mpsc::UnboundedSender<AiEvent>) {
        *self.events.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    }

    /// Tell the loop that new jobs were queued.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// One job, start to finish (no queue bookkeeping): cache check → provider → validation → storage.
    pub async fn process(&self, job: &Job, provider: &dyn AiProvider) -> Result<Outcome> {
        let Some(row) = self.store.listing_row(&job.domain, job.listing_id)? else { return Ok(Outcome::Gone) };
        let hash = content_hash(&row);
        let model = provider.model();
        let forced = matches!(job.reason.as_str(), "manual" | "button" | "price_drop");
        if !forced && self.store.ai_cached(&job.domain, job.listing_id)?.is_some_and(|(h, m)| h == hash && m == model) {
            return Ok(Outcome::Cached);
        }
        let history = self.store.price_history_of(row.search_id, row.listing_id)?;
        let settings = AiSettings::load(&self.store);
        let mut payload = super::with_search_context(super::listing_payload(&row, &history), super::search_context(&self.store, row.search_id));
        payload["local_analysis"] = {
            let (store, row) = (self.store.clone(), row.clone());
            // thousands of comparisons: not on the async threads
            tokio::task::spawn_blocking(move || {
                let row = store.assessed(Some(row.clone()))?.unwrap_or(row);
                crate::sml::similar(&store, &row).map(|r| crate::sml::for_ai(&row, &r))
            }).await??
        };
        let req = super::build_request_for(&settings, payload);
        let started = Instant::now();
        let mut usage = super::setup::Usage { provider: settings.provider.clone(), model: model.clone(), kind: "analyze".into(), profile: super::setup::active_profile(&self.store), ..Default::default() };
        let done = match provider.complete(&req).await {
            Ok(c) => {
                usage.prompt_tokens = c.prompt_tokens;
                usage.completion_tokens = c.completion_tokens;
                usage.cost = super::setup::cost_of(&settings, c.prompt_tokens, c.completion_tokens);
                match scoring::validate(&c.text, &model, &chrono::Utc::now().to_rfc3339()) {
                    Ok(a) => Ok((a, c)),
                    Err(e) => {
                        let ev = crate::diag::report(crate::diag::Failure::kind(crate::diag::Category::Api, &settings.provider, "parse", &settings.endpoint, "api_bad_format", &e.to_string()).with_body(&c.text));
                        Err(anyhow!("{}: {}", ev.title, ev.cause))
                    }
                }
            }
            Err(e) => Err(e),
        };
        let lang = crate::i18n::lang();
        let done = match done {
            Ok((a, c)) if settings.provider != "mcp" && super::wrong_language(&a.texts(), lang) => {
                // once; if it does not help the first answer is still a valid one
                let second = provider.complete(&super::insist_on_language(&req, lang)).await.ok();
                match second.and_then(|c| Some((scoring::validate(&c.text, &model, &chrono::Utc::now().to_rfc3339()).ok()?, c))).filter(|(a, _)| !super::wrong_language(&a.texts(), lang)) {
                    Some(better) => Ok(better),
                    None => Ok((a, c)),
                }
            }
            d => d,
        };
        usage.ms = started.elapsed().as_millis() as i64;
        usage.ok = done.is_ok();
        let _ = self.store.ai_usage_add(&usage);
        let (analysis, c) = done?;
        self.store.ai_save(&job.domain, job.listing_id, &analysis, &hash)?;
        let meta = super::setup::meta_json(&settings, &usage.profile, &model, usage.ms, c.prompt_tokens, c.completion_tokens);
        let _ = self.store.ai_set_meta(&job.domain, job.listing_id, &meta);
        Ok(Outcome::Analyzed(analysis.score))
    }

    /// Queue a listing when AI is enabled and configured. Returns whether a new job was created.
    pub fn enqueue(&self, domain: &str, listing_id: i64, reason: &str) -> Result<bool> {
        let s = AiSettings::load(&self.store);
        if !s.enabled || !s.is_ready() {
            return Ok(false);
        }
        let created = self.store.ai_enqueue(domain, listing_id, reason)?;
        if created {
            self.wake();
        }
        Ok(created)
    }

    pub async fn run(self: Arc<Self>) {
        match self.store.ai_recover_running() {
            Ok(n) if n > 0 => tracing::info!("ai: {n} interrupted job(s) re-queued"),
            Err(e) => tracing::warn!("ai: recover: {e}"),
            _ => {}
        }
        let mut current: Option<(AiSettings, Arc<dyn AiProvider>, Arc<Semaphore>)> = None;
        let mut last_start: Option<Instant> = None;
        loop {
            let s = AiSettings::load(&self.store);
            if !s.enabled || !s.is_ready() {
                current = None;
                self.sleep().await;
                continue;
            }
            if current.as_ref().is_none_or(|c| c.0 != s) {
                match (self.factory)(&s) {
                    Ok(p) => current = Some((s.clone(), p, Arc::new(Semaphore::new(s.max_parallel as usize)))),
                    Err(e) => {
                        tracing::warn!("ai: provider: {e}");
                        current = None;
                        self.sleep().await;
                        continue;
                    }
                }
            }
            let (settings, provider, sem) = current.clone().expect("set above");
            let Ok(permit) = sem.clone().acquire_owned().await else { continue };
            let job = match self.store.ai_claim_next() {
                Ok(Some(j)) => j,
                Ok(None) => {
                    drop(permit);
                    self.sleep().await;
                    continue;
                }
                Err(e) => {
                    tracing::warn!("ai: claim: {e}");
                    drop(permit);
                    self.sleep().await;
                    continue;
                }
            };
            // requests-per-minute limit: keep a minimum gap between starts
            let gap = Duration::from_secs_f64(60.0 / settings.requests_per_minute as f64);
            if let Some(wait) = last_start.and_then(|t| gap.checked_sub(t.elapsed())) {
                tokio::time::sleep(wait).await;
            }
            last_start = Some(Instant::now());
            let me = self.clone();
            let limit = Duration::from_secs(settings.timeout_s + 15);
            tokio::spawn(async move {
                let res = match tokio::time::timeout(limit, me.process(&job, provider.as_ref())).await {
                    Ok(r) => r,
                    Err(_) => Err(anyhow!("{}", crate::i18n::tr("время анализа истекло"))),
                };
                match res {
                    Ok(outcome) => {
                        let _ = me.store.ai_complete(job.id);
                        if let Some(tx) = me.events.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                            let _ = tx.send(AiEvent { job: job.clone(), outcome });
                        }
                    }
                    Err(e) => {
                        tracing::warn!("ai: job {} ({}:{}) failed: {e}", job.id, job.domain, job.listing_id);
                        // only when no further attempt follows: whoever asked must not wait for nothing
                        if me.store.ai_fail(job.id, &e.to_string()).unwrap_or(false)
                            && let Some(tx) = me.events.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
                        {
                            let _ = tx.send(AiEvent { job: job.clone(), outcome: Outcome::Failed(e.to_string()) });
                        }
                    }
                }
                (me.changed)();
                drop(permit);
            });
        }
    }

    async fn sleep(&self) {
        tokio::select! {
            _ = self.wake.notified() => {}
            _ = tokio::time::sleep(self.idle) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::AnalysisRequest;
    use crate::store::Search;
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// Scripted provider: records calls and concurrency, can fail for chosen titles.
    struct Mock {
        calls: AtomicUsize,
        running: AtomicUsize,
        peak: AtomicUsize,
        fail_title: Option<&'static str>,
        asked: Mutex<String>,
        answer: Mutex<String>,
        delay: Duration,
    }
    impl Mock {
        fn new(answer: &str) -> Arc<Self> {
            Arc::new(Self { calls: 0.into(), running: 0.into(), peak: 0.into(), asked: Mutex::default(), fail_title: None, answer: Mutex::new(answer.into()), delay: Duration::ZERO })
        }
    }
    #[async_trait]
    impl AiProvider for Arc<Mock> {
        fn model(&self) -> String {
            "mock-1".into()
        }
        async fn analyze(&self, req: &AnalysisRequest) -> Result<String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self.asked.lock().unwrap() = req.user.clone();
            let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(self.delay).await;
            self.running.fetch_sub(1, Ordering::SeqCst);
            if self.fail_title.is_some_and(|t| req.user.contains(t)) {
                return Err(anyhow!("provider exploded"));
            }
            Ok(self.answer.lock().unwrap().clone())
        }
    }

    const GOOD: &str = r#"{"score": 84, "summary": "ок", "pros": ["a"], "risks": ["b"], "hidden_costs": [], "cost_level": "low", "confidence": 0.9}"#;

    fn store_with(titles: &[&str]) -> Arc<Store> {
        let st = Arc::new(Store::memory().unwrap());
        st.add_search(&Search { name: "s".into(), domain: "olx.pl".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        for (i, t) in titles.iter().enumerate() {
            st.c()
                .execute(
                    "INSERT INTO listings(search_id,listing_id,title,url,price,currency,price_local,first_seen,notified,domain,description) VALUES(1,?1,?2,'u',10,'PLN',10,'2026-12-01T00:00:00Z',1,'olx.pl','opis')",
                    rusqlite::params![i as i64 + 1, t],
                )
                .unwrap();
        }
        st
    }
    fn engine(st: &Arc<Store>) -> Arc<Engine> {
        Engine::new(st.clone(), Arc::new(|_| Err(anyhow!("unused"))), Arc::new(|| {}))
    }
    fn job(id: i64, reason: &str) -> Job {
        Job { id: 0, domain: "olx.pl".into(), listing_id: id, status: "running".into(), reason: reason.into(), attempts: 1, error: None, title: None, notify_target: None }
    }

    #[tokio::test]
    async fn analyzes_stores_and_derives_verdict_from_score() {
        let st = store_with(&["Rower"]);
        let (e, p) = (engine(&st), Mock::new(GOOD));
        assert_eq!(e.process(&job(1, "new"), &p).await.unwrap(), Outcome::Analyzed(84));
        let row = st.listing_row("olx.pl", 1).unwrap().unwrap();
        let a = row.ai.unwrap();
        assert_eq!((a.score, a.verdict.as_str(), a.model.as_str()), (84, "good", "mock-1"));
        assert_eq!((a.pros, a.risks), (vec!["a".to_string()], vec!["b".to_string()]));
    }

    #[tokio::test]
    async fn an_answer_in_another_language_is_asked_for_once_more() {
        let st = store_with(&["Rower"]);
        let english = r#"{"score": 84, "summary": "A fair price for a used bicycle in a good technical condition, worth a look", "pros": [], "risks": [], "hidden_costs": [], "cost_level": "low", "confidence": 0.9}"#;
        let (e, p) = (engine(&st), Mock::new(english));
        assert_eq!(e.process(&job(1, "new"), &p).await.unwrap(), Outcome::Analyzed(84), "still a valid answer");
        assert_eq!(p.calls.load(Ordering::SeqCst), 2, "once more, not endlessly");
        assert!(p.asked.lock().unwrap().ends_with("на русском языке."));
    }

    #[tokio::test]
    async fn the_model_gets_what_the_program_found_out_itself() {
        let st = store_with(&["iPhone 13 128GB", "Айфон 13 128 гб", "iPhone 13 128GB czarny", "iPhone 13 128gb", "iPhone 14 128GB"]);
        let (e, p) = (engine(&st), Mock::new(GOOD));
        e.process(&job(1, "new"), &p).await.unwrap();
        let asked = p.asked.lock().unwrap().clone();
        assert!(asked.contains("\"local_analysis\"") && asked.contains("\"median\": 10.0") && asked.contains("\"count\": 3"), "{asked}");
        assert!(asked.contains("not_stated"), "unknown is marked as unknown");
    }

    #[tokio::test]
    async fn cache_prevents_repeat_calls_until_content_or_model_changes_or_forced() {
        let st = store_with(&["Rower"]);
        let (e, p) = (engine(&st), Mock::new(GOOD));
        e.process(&job(1, "new"), &p).await.unwrap();
        assert_eq!(e.process(&job(1, "new"), &p).await.unwrap(), Outcome::Cached);
        assert_eq!(p.calls.load(Ordering::SeqCst), 1);
        // manual and price-drop requests always re-analyse
        assert_eq!(e.process(&job(1, "manual"), &p).await.unwrap(), Outcome::Analyzed(84));
        assert_eq!(e.process(&job(1, "price_drop"), &p).await.unwrap(), Outcome::Analyzed(84));
        assert_eq!(p.calls.load(Ordering::SeqCst), 3);
        // changed text → cache miss
        st.c().execute("UPDATE listings SET description='zupełnie inny opis' WHERE listing_id=1", []).unwrap();
        assert_eq!(e.process(&job(1, "new"), &p).await.unwrap(), Outcome::Analyzed(84));
        assert_eq!(p.calls.load(Ordering::SeqCst), 4);
        // a price change alone does not
        st.c().execute("UPDATE listings SET price=5, price_local=5 WHERE listing_id=1", []).unwrap();
        assert_eq!(e.process(&job(1, "new"), &p).await.unwrap(), Outcome::Cached);
        // different model → cache miss
        st.c().execute("UPDATE ai_analysis SET model='other'", []).unwrap();
        assert_eq!(e.process(&job(1, "new"), &p).await.unwrap(), Outcome::Analyzed(84));
    }

    #[tokio::test]
    async fn bad_answers_store_nothing_and_missing_listing_is_gone() {
        let st = store_with(&["Rower"]);
        let (e, p) = (engine(&st), Mock::new("sorry, I cannot do that"));
        assert!(e.process(&job(1, "new"), &p).await.is_err());
        assert!(st.listing_row("olx.pl", 1).unwrap().unwrap().ai.is_none(), "no analysis is better than an invented one");
        assert_eq!(e.process(&job(999, "new"), &p).await.unwrap(), Outcome::Gone);
    }

    #[tokio::test]
    async fn disabled_ai_queues_nothing() {
        let st = store_with(&["Rower"]);
        let e = engine(&st);
        assert!(!e.enqueue("olx.pl", 1, "new").unwrap(), "AI is off by default");
        AiSettings { enabled: true, provider: "openai".into(), endpoint: "http://x/v1".into(), model: "m".into(), ..Default::default() }.save(&st).unwrap();
        assert!(e.enqueue("olx.pl", 1, "new").unwrap());
        assert!(!e.enqueue("olx.pl", 1, "new").unwrap(), "already queued");
        assert_eq!(st.ai_queue_counts().unwrap(), (1, 0, 0));
    }

    #[tokio::test]
    async fn loop_respects_parallel_limit_retries_failures_and_never_double_analyses() {
        let st = store_with(&["a1", "a2", "a3", "a4", "boom5"]);
        AiSettings { enabled: true, provider: "openai".into(), endpoint: "http://x/v1".into(), model: "m".into(), max_parallel: 2, requests_per_minute: 600, ..Default::default() }.save(&st).unwrap();
        let mock = Arc::new(Mock { calls: 0.into(), running: 0.into(), peak: 0.into(), asked: Mutex::default(), fail_title: Some("boom5"), answer: Mutex::new(GOOD.into()), delay: Duration::from_millis(60) });
        let m2 = mock.clone();
        let changed = Arc::new(AtomicUsize::new(0));
        let c2 = changed.clone();
        let factory: ProviderFactory = Arc::new(move |_| Ok(Arc::new(m2.clone()) as Arc<dyn AiProvider>));
        let mut e = Arc::try_unwrap(Engine::new(st.clone(), factory, Arc::new(move || { c2.fetch_add(1, Ordering::SeqCst); }))).ok().unwrap();
        e.idle = Duration::from_millis(20);
        let e = Arc::new(e);
        for i in 1..=5 {
            e.enqueue("olx.pl", i, "new").unwrap();
        }
        let handle = tokio::spawn(e.clone().run());
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let analysed: i64 = st.c().query_row("SELECT COUNT(*) FROM ai_analysis", [], |r| r.get(0)).unwrap();
            if analysed == 4 && st.ai_queue_counts().unwrap().1 == 0 && mock.running.load(Ordering::SeqCst) == 0 {
                break;
            }
            assert!(Instant::now() < deadline, "engine did not finish: {:?}", st.ai_queue_counts());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        handle.abort();
        assert!(mock.peak.load(Ordering::SeqCst) <= 2, "max_parallel exceeded: {}", mock.peak.load(Ordering::SeqCst));
        assert!(changed.load(Ordering::SeqCst) >= 5, "GUI must be told about every finished job");
        // the failing listing was re-queued with a back-off and keeps its error, others are done
        let jobs = st.ai_jobs(10).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].listing_id, jobs[0].status.as_str(), jobs[0].attempts), (5, "queued", 1));
        assert!(jobs[0].error.as_deref().unwrap().contains("exploded"));
        assert_eq!(mock.calls.load(Ordering::SeqCst), 5, "each listing analysed exactly once so far");
    }

    #[tokio::test]
    async fn finished_jobs_are_announced_with_their_asker() {
        let st = store_with(&["Rower"]);
        AiSettings { enabled: true, provider: "openai".into(), endpoint: "http://x/v1".into(), model: "m".into(), requests_per_minute: 600, ..Default::default() }.save(&st).unwrap();
        let mock = Mock::new(GOOD);
        let m2 = mock.clone();
        let factory: ProviderFactory = Arc::new(move |_| Ok(Arc::new(m2.clone()) as Arc<dyn AiProvider>));
        let mut e = Arc::try_unwrap(Engine::new(st.clone(), factory, Arc::new(|| {}))).ok().unwrap();
        e.idle = Duration::from_millis(20);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        e.set_events(tx);
        st.ai_enqueue_for("olx.pl", 1, "manual", Some(42)).unwrap();
        let handle = tokio::spawn(Arc::new(e).run());
        let ev = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.expect("event within 10 s").unwrap();
        handle.abort();
        assert_eq!((ev.job.listing_id, ev.job.notify_target, ev.outcome), (1, Some(42), Outcome::Analyzed(84)));
    }

    #[tokio::test]
    async fn interrupted_jobs_resume_after_restart() {
        let st = store_with(&["Rower"]);
        AiSettings { enabled: true, provider: "openai".into(), endpoint: "http://x/v1".into(), model: "m".into(), requests_per_minute: 600, ..Default::default() }.save(&st).unwrap();
        st.ai_enqueue("olx.pl", 1, "new").unwrap();
        st.ai_claim_next().unwrap(); // "crash" while running
        assert_eq!(st.ai_queue_counts().unwrap(), (0, 1, 0));
        let mock = Mock::new(GOOD);
        let m2 = mock.clone();
        let factory: ProviderFactory = Arc::new(move |_| Ok(Arc::new(m2.clone()) as Arc<dyn AiProvider>));
        let mut e = Arc::try_unwrap(Engine::new(st.clone(), factory, Arc::new(|| {}))).ok().unwrap();
        e.idle = Duration::from_millis(20);
        let handle = tokio::spawn(Arc::new(e).run());
        let deadline = Instant::now() + Duration::from_secs(10);
        while st.listing_row("olx.pl", 1).unwrap().unwrap().ai.is_none() {
            assert!(Instant::now() < deadline, "recovered job was never processed");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        handle.abort();
        assert_eq!(st.ai_queue_counts().unwrap(), (0, 0, 0));
    }
}
