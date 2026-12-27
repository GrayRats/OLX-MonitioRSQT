//! Analysis of several selected listings as one batch. A batch is only a list of listings (table `ai_batches`):
//! the work is done by the ordinary analysis queue and engine, and the progress is derived from the queue and the
//! stored analyses, so it survives a restart. One listing that fails does not affect the others.
//! The caller wakes the engine after [`Store::batch_start`] / [`Store::batch_retry_failed`] (it also polls by itself).
use super::{AiSettings, content_hash, provider};
use crate::listings::Row;
use crate::store::Store;
use anyhow::{Result, anyhow, bail};
use chrono::DateTime;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

pub const MAX_BATCH: usize = 20;
/// Newest listings the price reference is computed from (as for the listing card).
const CANDIDATES: usize = 3000;
const MAX_TITLE_CHARS: usize = 200;
/// The same reason as a single manual analysis: the engine always analyses anew.
const REASON: &str = "manual";

/// One listing of a batch, as stored in `ai_batches.keys`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct Entry {
    key: String,
    /// Kept so that a listing deleted later can still be named.
    title: String,
    /// The stored analysis was still valid: nothing was queued.
    cached: bool,
    /// The queue job this listing waits for.
    job: Option<i64>,
    /// The batch created that job (only then may it cancel it).
    owned: bool,
    cancelled: bool,
}

struct Batch {
    id: i64,
    title: String,
    created_at: String,
    entries: Vec<Entry>,
}

/// A batch in the history list.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BatchInfo {
    pub id: i64,
    pub title: String,
    pub created_at: String,
    pub total: usize,
}

struct State {
    status: &'static str,
    error: Option<String>,
    /// `None` when the listing is missing.
    row: Option<Row>,
}

fn not_found() -> anyhow::Error {
    anyhow!("{}", crate::i18n::tr("Пакет анализа не найден"))
}

/// The settings, when analysis can actually run.
fn ready_settings(store: &Store) -> Result<AiSettings> {
    let s = AiSettings::load(store);
    if !s.enabled {
        bail!("{}", crate::i18n::tr("AI выключен: включите его на вкладке «AI»"));
    }
    if !s.is_ready() {
        bail!("{}", crate::i18n::tr("AI не настроен: укажите провайдера, модель и адрес"));
    }
    Ok(s)
}

/// Is `at` not older than `since`? (RFC 3339; unreadable values count as older.)
fn not_older(at: &str, since: &str) -> bool {
    matches!((DateTime::parse_from_rfc3339(at), DateTime::parse_from_rfc3339(since)), (Ok(a), Ok(s)) if a >= s)
}

impl Store {
    /// A listing that is in the database and was not deleted by the user.
    fn batch_listing(&self, domain: &str, listing_id: i64) -> Result<Option<Row>> {
        let excluded = self
            .c()
            .query_row("SELECT excluded FROM listing_meta WHERE domain=?1 AND listing_id=?2", params![domain, listing_id], |r| r.get::<_, i64>(0))
            .optional()?
            .is_some_and(|x| x != 0);
        if excluded { Ok(None) } else { self.listing_row(domain, listing_id) }
    }

    /// Is the stored analysis still valid for the listing's content and the current model (the engine's cache rule)?
    fn batch_cache_valid(&self, row: &Row, model: &str) -> Result<bool> {
        Ok(self.ai_cached(&row.domain, row.listing_id)?.is_some_and(|(h, m)| h == content_hash(row) && m == model))
    }

    /// Start the analysis of 1..=[`MAX_BATCH`] listings (`domain:id` keys; repeats count once).
    /// Without `force` a listing with a still valid analysis is not queued.
    pub fn batch_start(&self, keys: &[String], title: &str, force: bool) -> Result<i64> {
        let mut seen = HashSet::new();
        let mut wanted = vec![];
        for k in keys {
            let (domain, id) = crate::bulk::parse_key(k)?;
            if seen.insert((domain, id)) {
                wanted.push((domain, id));
            }
        }
        if wanted.is_empty() || wanted.len() > MAX_BATCH {
            bail!("{}", crate::i18n::trf("Для анализа пакетом выберите от 1 до {0} объявлений, выбрано: {1}", &[&MAX_BATCH, &wanted.len()]));
        }
        let mut rows = vec![];
        for (domain, id) in wanted {
            let row = self.batch_listing(domain, id)?.ok_or_else(|| anyhow!("{}: {domain}:{id}", crate::i18n::tr("Объявление не найдено")))?;
            rows.push(row);
        }

        // the model as the provider names it (an MCP server has its own label), only needed to judge stored analyses
        let model = if !force && rows.iter().any(|r| r.ai.is_some()) { provider::build(&AiSettings::load(self)).ok().map(|p| p.model()) } else { None };
        let mut entries = vec![];
        for r in &rows {
            let cached = match &model {
                Some(m) => self.batch_cache_valid(r, m)?,
                None => false,
            };
            entries.push(Entry { key: r.key(), title: r.title.clone(), cached, ..Default::default() });
        }
        if entries.iter().any(|e| !e.cached) {
            ready_settings(self)?;
        }

        let title: String = title.trim().chars().take(MAX_TITLE_CHARS).collect();
        let title = if title.is_empty() { crate::i18n::trf("Анализ объявлений: {0}", &[&entries.len()]) } else { title };
        // stored before anything is queued: a crash in between must not leave unexplained jobs
        let id = {
            let c = self.c();
            c.execute(
                "INSERT INTO ai_batches(title,keys,created_at) VALUES(?1,?2,?3)",
                params![title, serde_json::to_string(&entries)?, chrono::Utc::now().to_rfc3339()],
            )?;
            c.last_insert_rowid()
        };
        for (e, r) in entries.iter_mut().zip(&rows).filter(|(e, _)| !e.cached) {
            let (job, created) = self.ai_enqueue_job(&r.domain, r.listing_id, REASON, None)?;
            (e.job, e.owned) = (Some(job), created);
        }
        self.batch_put(id, &entries)?;
        Ok(id)
    }

    fn batch_put(&self, id: i64, entries: &[Entry]) -> Result<()> {
        let keys = serde_json::to_string(entries)?;
        self.c().execute("UPDATE ai_batches SET keys=?2 WHERE id=?1", params![id, keys])?;
        Ok(())
    }

    fn batch_load(&self, id: i64) -> Result<Batch> {
        let found = self
            .c()
            .query_row("SELECT title,keys,created_at FROM ai_batches WHERE id=?1", [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
            .optional()?;
        let (title, keys, created_at) = found.ok_or_else(not_found)?;
        Ok(Batch { id, title, created_at, entries: serde_json::from_str(&keys)? })
    }

    /// `(id, status, error)` of the queue rows of a listing, newest first.
    fn batch_jobs_of(&self, domain: &str, listing_id: i64) -> Result<Vec<(i64, String, Option<String>)>> {
        let c = self.c();
        let mut s = c.prepare("SELECT id,status,error FROM ai_queue WHERE domain=?1 AND listing_id=?2 ORDER BY id DESC")?;
        let v = s.query_map(params![domain, listing_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }

    fn batch_state(&self, e: &Entry, created_at: &str) -> Result<State> {
        let (domain, id) = crate::bulk::parse_key(&e.key)?;
        // the queue first, the analysis second: the engine stores the result before it removes the job
        let jobs = self.batch_jobs_of(domain, id)?;
        let Some(row) = self.batch_listing(domain, id)? else { return Ok(State { status: "missing", error: None, row: None }) };
        let active = jobs.iter().find(|j| j.1 == "queued" || j.1 == "running");
        let failed = jobs.iter().find(|j| j.1 == "failed" && e.job.is_some_and(|own| j.0 >= own));
        let (status, error) = if e.cached {
            ("cached", None)
        } else if row.ai.as_ref().is_some_and(|a| not_older(&a.analyzed_at, created_at)) {
            ("done", None)
        } else if e.cancelled {
            ("cancelled", Some(crate::i18n::tr("Анализ отменён")))
        } else if let Some(j) = active {
            (if j.1 == "running" { "running" } else { "queued" }, None)
        } else if let Some(j) = failed {
            ("failed", j.2.clone())
        } else if !e.owned && row.ai.is_some() && self.ai_cached(domain, id)?.is_some_and(|(h, _)| h == content_hash(&row)) {
            // a job that was waiting before the batch found its stored analysis still valid
            ("cached", None)
        } else {
            ("failed", Some(crate::i18n::tr("Анализ не выполнен: задание убрано из очереди")))
        };
        Ok(State { status, error, row: Some(row) })
    }

    /// Progress and results of a batch. Prices are compared by the program itself, never taken from the model.
    pub fn batch_status(&self, id: i64) -> Result<Value> {
        let b = self.batch_load(id)?;
        let candidates = self.newest_listings(CANDIDATES)?;
        let mut rows = vec![];
        let mut counts: std::collections::HashMap<&str, usize> = Default::default();
        let states = b.entries.iter().map(|e| self.batch_state(e, &b.created_at)).collect::<Result<Vec<_>>>()?;
        let present: Vec<Row> = states.iter().filter_map(|s| s.row.clone()).collect();
        let mut markets = crate::sml::reports(&present, &candidates).into_iter().map(|r| r.market);
        for (e, s) in b.entries.iter().zip(states) {
            *counts.entry(s.status).or_default() += 1;
            let market = s.row.as_ref().and_then(|_| markets.next().flatten());
            let percent = market.as_ref().and_then(|m| m.percent);
            // an analysis older than the batch is shown only when it was deliberately reused
            let ai = s.row.as_ref().filter(|_| matches!(s.status, "done" | "cached")).and_then(|r| r.ai.as_ref());
            let r = s.row.as_ref();
            rows.push(json!({
                "key": e.key,
                "title": r.map_or(e.title.as_str(), |r| r.title.as_str()),
                "url": r.map(|r| &r.url),
                "price": r.and_then(|r| r.price),
                "currency": r.and_then(|r| r.currency.as_ref()),
                "state": r.and_then(|r| r.state.as_ref()),
                "market": market.as_ref().map(|m| json!({"median": m.median, "min": m.min, "max": m.max, "count": m.count})),
                "deviation_percent": percent,
                "comparable": percent.is_some(),
                "score": ai.map(|a| a.score),
                "verdict": ai.map(|a| &a.verdict),
                "risk": ai.and_then(|a| a.risks.first()),
                "status": s.status,
                "error": s.error,
            }));
        }
        let n = |k: &str| counts.get(k).copied().unwrap_or(0);
        Ok(json!({
            "id": b.id,
            "title": b.title,
            "created_at": b.created_at,
            "total": b.entries.len(),
            "done": n("done"),
            "failed": n("failed"),
            "cancelled": n("cancelled"),
            "cached": n("cached"),
            "running": n("running"),
            "queued": n("queued"),
            "missing": n("missing"),
            "finished": n("running") + n("queued") == 0,
            "rows": rows,
        }))
    }

    /// Remove the jobs of this batch that are still waiting; returns how many. A job that somebody else also
    /// waits for (a chat, another batch) stays.
    pub fn batch_cancel(&self, id: i64) -> Result<usize> {
        let mut b = self.batch_load(id)?;
        let mut others = vec![];
        for info in self.batches(i64::MAX)? {
            if info.id != id {
                match self.batch_load(info.id) {
                    Ok(o) => others.push(o),
                    Err(err) => tracing::warn!("ai: batch {}: {err}", info.id),
                }
            }
        }
        let mut removed = 0;
        for e in &mut b.entries {
            let Some(job) = e.job.filter(|_| e.owned && !e.cancelled) else { continue };
            let waiting = self
                .c()
                .query_row("SELECT notify_target IS NULL FROM ai_queue WHERE id=?1 AND status='queued'", [job], |r| r.get::<_, bool>(0))
                .optional()?;
            if waiting != Some(true) {
                continue; // running, finished, failed, or a chat waits for the answer
            }
            let heir = others.iter_mut().find(|o| o.entries.iter().any(|x| x.job == Some(job) && !x.cancelled));
            if let Some(o) = heir {
                for x in o.entries.iter_mut().filter(|x| x.job == Some(job)) {
                    x.owned = true;
                }
                self.batch_put(o.id, &o.entries)?;
            } else if self.c().execute("DELETE FROM ai_queue WHERE id=?1 AND status='queued' AND notify_target IS NULL", [job])? == 0 {
                continue; // the engine took it in the meantime
            } else {
                removed += 1;
            }
            e.cancelled = true;
        }
        self.batch_put(id, &b.entries)?;
        Ok(removed)
    }

    /// Queue the failed (and cancelled) listings of a batch again; returns how many.
    pub fn batch_retry_failed(&self, id: i64) -> Result<usize> {
        let mut b = self.batch_load(id)?;
        let mut failed = vec![];
        for (i, e) in b.entries.iter().enumerate() {
            match self.batch_state(e, &b.created_at) {
                Ok(s) if matches!(s.status, "failed" | "cancelled") => failed.push(i),
                Ok(_) => {}
                Err(err) => tracing::warn!("ai: batch {id}, {}: {err}", e.key),
            }
        }
        if failed.is_empty() {
            return Ok(0);
        }
        ready_settings(self)?;
        let mut n = 0;
        for i in failed {
            let e = &mut b.entries[i];
            let queued = crate::bulk::parse_key(&e.key).and_then(|(domain, listing)| {
                let (job, created) = self.ai_enqueue_job(domain, listing, REASON, None)?;
                // the old failure is replaced, and "retry all" must not revive it next to the new job
                self.c().execute("DELETE FROM ai_queue WHERE domain=?1 AND listing_id=?2 AND status='failed' AND id<?3", params![domain, listing, job])?;
                Ok((job, created))
            });
            match queued {
                Ok((job, created)) => {
                    (e.job, e.owned, e.cancelled) = (Some(job), created, false);
                    n += 1;
                }
                Err(err) => tracing::warn!("ai: batch {id}, {}: {err}", e.key),
            }
        }
        self.batch_put(id, &b.entries)?;
        Ok(n)
    }

    /// The newest batches first.
    pub fn batches(&self, limit: i64) -> Result<Vec<BatchInfo>> {
        let c = self.c();
        let mut s = c.prepare("SELECT id,title,created_at,keys FROM ai_batches ORDER BY id DESC LIMIT ?1")?;
        let v = s
            .query_map([limit.max(0)], |r| {
                let total = serde_json::from_str::<Vec<Value>>(&r.get::<_, String>(3)?).map_or(0, |v| v.len());
                Ok(BatchInfo { id: r.get(0)?, title: r.get(1)?, created_at: r.get(2)?, total })
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }

    /// Forget a batch. Its analyses (and jobs still in the queue) stay.
    pub fn batch_delete(&self, id: i64) -> Result<bool> {
        Ok(self.c().execute("DELETE FROM ai_batches WHERE id=?1", [id])? > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::AnalysisRequest;
    use crate::ai::analyzer::{Engine, Outcome};
    use crate::ai::provider::AiProvider;
    use crate::store::Search;
    use async_trait::async_trait;
    use std::sync::{Arc, Mutex};

    const GOOD: &str = r#"{"score": 84, "summary": "ок", "pros": ["a"], "risks": ["первый риск", "второй"], "hidden_costs": [], "cost_level": "low", "confidence": 0.9}"#;

    #[derive(Default)]
    struct Mock {
        asked: Mutex<Vec<AnalysisRequest>>,
        fail: Mutex<Option<&'static str>>,
    }
    #[async_trait]
    impl AiProvider for Mock {
        fn model(&self) -> String {
            "mock-1".into()
        }
        async fn analyze(&self, req: &AnalysisRequest) -> Result<String> {
            self.asked.lock().unwrap().push(req.clone());
            if self.fail.lock().unwrap().is_some_and(|t| req.user.contains(t)) {
                return Err(anyhow!("provider exploded"));
            }
            Ok(GOOD.into())
        }
    }

    fn configure(st: &Store) {
        // one attempt, so that a failure is final at once
        AiSettings { enabled: true, provider: "openai".into(), endpoint: "http://127.0.0.1:9/v1".into(), model: "mock-1".into(), retries: 1, ..Default::default() }.save(st).unwrap();
    }

    fn add(st: &Store, id: i64, title: &str, price: f64) {
        st.c()
            .execute(
                "INSERT INTO listings(search_id,listing_id,title,url,price,currency,price_local,first_seen,notified,domain,description,state) VALUES(1,?1,?2,'https://x/'||?1,?3,'PLN',?3,'2026-12-01T00:00:00Z',1,'olx.pl','opis','used')",
                params![id, title, price],
            )
            .unwrap();
    }

    fn fill(st: &Store, n: i64) {
        configure(st);
        st.add_search(&Search { name: "s".into(), domain: "olx.pl".into(), query: "q".into(), sort: "newest".into(), interval_s: 300, active: true, ..Default::default() }).unwrap();
        for i in 1..=n {
            add(st, i, &format!("Towar{i}"), 10.0);
        }
    }

    fn store(n: i64) -> Arc<Store> {
        let st = Arc::new(Store::memory().unwrap());
        fill(&st, n);
        st
    }

    fn keys(ids: impl IntoIterator<Item = i64>) -> Vec<String> {
        ids.into_iter().map(|i| format!("olx.pl:{i}")).collect()
    }

    /// Process the next job the way the engine's loop does.
    async fn step(st: &Arc<Store>, mock: &Mock) -> Option<Outcome> {
        let engine = Engine::new(st.clone(), Arc::new(|_| Err(anyhow!("unused"))), Arc::new(|| {}));
        let job = st.ai_claim_next().unwrap()?;
        match engine.process(&job, mock).await {
            Ok(o) => {
                st.ai_complete(job.id).unwrap();
                Some(o)
            }
            Err(e) => {
                st.ai_fail(job.id, &e.to_string()).unwrap();
                Some(Outcome::Failed(e.to_string()))
            }
        }
    }

    async fn drain(st: &Arc<Store>, mock: &Mock) {
        while step(st, mock).await.is_some() {}
    }

    /// `(done, failed, cached, running, queued, finished)`
    fn counts(st: &Store, id: i64) -> (u64, u64, u64, u64, u64, bool) {
        let v = st.batch_status(id).unwrap();
        let n = |k: &str| v[k].as_u64().unwrap();
        (n("done"), n("failed"), n("cached"), n("running"), n("queued"), v["finished"].as_bool().unwrap())
    }

    fn statuses(st: &Store, id: i64) -> Vec<String> {
        st.batch_status(id).unwrap()["rows"].as_array().unwrap().iter().map(|r| r["status"].as_str().unwrap().to_string()).collect()
    }

    fn queued(st: &Store) -> i64 {
        st.ai_queue_counts().unwrap().0
    }

    #[test]
    fn batch_size_limits_and_duplicates() {
        let st = store(21);
        let err = |k: Vec<String>| st.batch_start(&k, "t", false).unwrap_err().to_string();
        let e = err(vec![]);
        assert!(e.contains("20") && e.contains("выбрано: 0"), "{e}");
        let e = err(keys(1..=21));
        assert!(e.contains("20") && e.contains("выбрано: 21"), "{e}");
        assert!(err(keys([1, 999])).contains("olx.pl:999"));
        assert!(st.batch_start(&["nonsense".into()], "t", false).is_err());
        assert_eq!((queued(&st), st.batches(10).unwrap().len()), (0, 0), "a refused batch leaves nothing behind");

        let one = st.batch_start(&keys([1]), "  ", false).unwrap();
        assert_eq!((counts(&st, one).4, st.batch_status(one).unwrap()["title"].as_str()), (1, Some("Анализ объявлений: 1")));
        let mut twice = keys(1..=20);
        twice.extend(keys(1..=20));
        let all = st.batch_start(&twice, "все", false).unwrap();
        assert_eq!((st.batch_status(all).unwrap()["total"].as_u64(), queued(&st)), (Some(20), 20));
        let list = st.batches(10).unwrap();
        assert_eq!(list.iter().map(|b| (b.id, b.total)).collect::<Vec<_>>(), vec![(all, 20), (one, 1)]);
        assert_eq!(st.batches(1).unwrap().len(), 1);
        assert!(st.batch_status(999).is_err() && st.batch_cancel(999).is_err() && st.batch_retry_failed(999).is_err());

        st.set_excluded("olx.pl", 21, true).unwrap();
        assert!(st.batch_start(&keys([21]), "t", false).is_err(), "a deleted listing does not exist for the user");
    }

    #[test]
    fn a_new_batch_needs_a_working_ai() {
        let st = store(1);
        AiSettings::default().save(&st).unwrap();
        assert!(st.batch_start(&keys([1]), "t", false).unwrap_err().to_string().contains("AI выключен"));
        assert_eq!(st.batches(10).unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_valid_analysis_is_reused_unless_forced_and_an_old_one_is_not_shown_as_the_result() {
        let st = store(3);
        let mock = Mock::default();
        st.batch_start(&keys([1, 2]), "first", false).unwrap();
        drain(&st, &mock).await;
        st.c().execute("UPDATE listings SET description='другое описание' WHERE listing_id=2", []).unwrap();

        let b = st.batch_start(&keys([1, 2, 3]), "again", false).unwrap();
        assert_eq!(statuses(&st, b), ["cached", "queued", "queued"]);
        let v = st.batch_status(b).unwrap();
        assert_eq!((v["rows"][0]["score"].as_i64(), v["rows"][0]["verdict"].as_str(), v["rows"][0]["risk"].as_str()), (Some(84), Some("good"), Some("первый риск")));
        assert!(v["rows"][1]["score"].is_null() && v["rows"][1]["risk"].is_null(), "the outdated analysis is not this batch's result: {v}");
        assert_eq!(queued(&st), 2);
        drain(&st, &mock).await;
        assert_eq!(counts(&st, b), (2, 0, 1, 0, 0, true));

        let forced = st.batch_start(&keys([1]), "forced", true).unwrap();
        assert_eq!(statuses(&st, forced), ["queued"]);
        assert!(st.batch_status(forced).unwrap()["rows"][0]["score"].is_null());
        drain(&st, &mock).await;
        assert_eq!(statuses(&st, forced), ["done"]);
        assert_eq!(mock.asked.lock().unwrap().len(), 5);

        // everything cached: no AI needed, nothing queued
        AiSettings { enabled: false, ..AiSettings::load(&st) }.save(&st).unwrap();
        let all = st.batch_start(&keys([1, 2, 3]), "cached", false).unwrap();
        assert_eq!((counts(&st, all), queued(&st)), ((0, 0, 3, 0, 0, true), 0));
    }

    #[tokio::test]
    async fn progress_one_failure_and_retry() {
        let st = store(3);
        let mock = Mock::default();
        *mock.fail.lock().unwrap() = Some("Towar2");
        let b = st.batch_start(&keys(1..=3), "t", false).unwrap();
        assert_eq!(counts(&st, b), (0, 0, 0, 0, 3, false));
        let job = st.ai_claim_next().unwrap().unwrap();
        assert_eq!(counts(&st, b), (0, 0, 0, 1, 2, false));
        st.ai_recover_running().unwrap();
        assert_eq!(job.listing_id, 1);
        step(&st, &mock).await;
        assert_eq!(counts(&st, b), (1, 0, 0, 0, 2, false));
        drain(&st, &mock).await;
        assert_eq!(counts(&st, b), (2, 1, 0, 0, 0, true));
        let v = st.batch_status(b).unwrap();
        assert!(v["rows"][1]["error"].as_str().unwrap().contains("exploded"), "{v}");
        assert!(v["rows"][1]["score"].is_null() && v["rows"][0]["error"].is_null());

        *mock.fail.lock().unwrap() = None;
        assert_eq!(st.batch_retry_failed(b).unwrap(), 1);
        assert_eq!((counts(&st, b), st.ai_queue_counts().unwrap()), ((2, 0, 0, 0, 1, false), (1, 0, 0)), "the old failed job is gone");
        drain(&st, &mock).await;
        assert_eq!(counts(&st, b), (3, 0, 0, 0, 0, true));
        assert_eq!(st.batch_retry_failed(b).unwrap(), 0);

        assert!(st.batch_delete(b).unwrap());
        assert!(!st.batch_delete(b).unwrap());
        assert!(st.batch_status(b).is_err());
        assert!(st.listing_row("olx.pl", 1).unwrap().unwrap().ai.is_some(), "analyses stay");
    }

    #[tokio::test]
    async fn cancel_removes_only_this_batchs_waiting_jobs() {
        let st = store(5);
        let mock = Mock::default();
        st.ai_enqueue("olx.pl", 1, "new").unwrap(); // queued before the batch
        let b = st.batch_start(&keys(1..=4), "t", false).unwrap();
        let second = st.batch_start(&keys([4, 5]), "shares 4", false).unwrap();
        step(&st, &mock).await; // listing 1
        st.ai_claim_next().unwrap(); // listing 2 is running
        st.ai_enqueue_for("olx.pl", 3, "button", Some(7)).unwrap(); // a chat waits for listing 3
        assert_eq!(st.batch_cancel(b).unwrap(), 0, "1 done, 2 running, 3 asked by a chat, 4 wanted by the other batch");
        assert_eq!(statuses(&st, b), ["done", "running", "queued", "cancelled"]);
        assert_eq!(statuses(&st, second), ["queued", "queued"]);
        assert_eq!(st.batch_cancel(second).unwrap(), 2, "the shared job passed to the second batch");
        assert_eq!(statuses(&st, second), ["cancelled", "cancelled"]);
        assert_eq!(st.batch_status(second).unwrap()["rows"][0]["error"], "Анализ отменён");
        assert_eq!(queued(&st), 1, "only the chat's job is left");
        assert_eq!(st.batch_retry_failed(second).unwrap(), 2);
        assert_eq!(statuses(&st, second), ["queued", "queued"]);

        let st = store(2);
        st.ai_enqueue("olx.pl", 1, "new").unwrap();
        let b = st.batch_start(&keys([1, 2]), "t", false).unwrap();
        assert_eq!(st.batch_cancel(b).unwrap(), 1);
        assert_eq!((statuses(&st, b), queued(&st)), (vec!["queued".to_string(), "cancelled".to_string()], 1));
    }

    #[tokio::test]
    async fn an_earlier_job_may_answer_from_the_cache_and_a_cleared_job_is_reported() {
        let st = store(2);
        let mock = Mock::default();
        st.batch_start(&keys([1]), "t", false).unwrap();
        drain(&st, &mock).await;
        st.ai_enqueue("olx.pl", 1, "new").unwrap();
        let b = st.batch_start(&keys([1, 2]), "forced", true).unwrap();
        assert_eq!(step(&st, &mock).await, Some(Outcome::Cached));
        st.c().execute("DELETE FROM ai_queue", []).unwrap();
        assert_eq!(statuses(&st, b), ["cached", "failed"]);
    }

    #[tokio::test]
    async fn a_batch_survives_a_restart_and_a_deleted_listing_is_missing() {
        let path = std::env::temp_dir().join(format!("kx-batch-{}-{}.db", std::process::id(), chrono::Utc::now().timestamp_nanos_opt().unwrap()));
        let mock = Mock::default();
        let id = {
            let st = Arc::new(Store::open(&path).unwrap());
            fill(&st, 3);
            let id = st.batch_start(&keys(1..=3), "перезапуск", false).unwrap();
            step(&st, &mock).await;
            st.ai_claim_next().unwrap(); // "crash" while running
            id
        };
        let st = Arc::new(Store::open(&path).unwrap());
        assert_eq!(counts(&st, id), (1, 0, 0, 1, 1, false));
        st.ai_recover_running().unwrap();
        assert_eq!(counts(&st, id), (1, 0, 0, 0, 2, false));
        st.set_excluded("olx.pl", 1, true).unwrap();
        st.c().execute("DELETE FROM listings WHERE listing_id=2", []).unwrap();
        drain(&st, &mock).await;
        let v = st.batch_status(id).unwrap();
        assert_eq!(statuses(&st, id), ["missing", "missing", "done"]);
        assert_eq!((v["rows"][1]["title"].as_str(), v["rows"][1]["url"].is_null(), v["rows"][1]["score"].is_null()), (Some("Towar2"), true, true));
        assert_eq!((v["missing"].as_u64(), v["finished"].as_bool()), (Some(2), Some(true)));
        drop(st);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[tokio::test]
    async fn prices_are_compared_by_the_program() {
        let st = store(1);
        for (id, price) in [(10, 90.0), (11, 100.0), (12, 110.0)] {
            add(&st, id, "iPhone 13 128GB", price);
        }
        add(&st, 13, "iPhone 13 128GB", 80.0);
        let b = st.batch_start(&keys([13, 1]), "t", false).unwrap();
        let v = st.batch_status(b).unwrap();
        assert_eq!(v["rows"][0]["market"], json!({"median": 100.0, "min": 90.0, "max": 110.0, "count": 3}));
        assert_eq!((v["rows"][0]["deviation_percent"].as_i64(), v["rows"][0]["comparable"].as_bool()), (Some(-20), Some(true)));
        assert!(v["rows"][1]["market"].is_null() && v["rows"][1]["deviation_percent"].is_null());
        assert_eq!(v["rows"][1]["comparable"], false);
        assert_eq!((v["rows"][0]["price"].as_f64(), v["rows"][0]["currency"].as_str(), v["rows"][0]["state"].as_str()), (Some(80.0), Some("PLN"), Some("used")));
    }

    #[tokio::test]
    async fn a_batch_job_uses_the_same_request_builder_and_sends_no_seller_date_region_bonus_or_delivery() {
        let st = store(0);
        let mut search = st.searches().unwrap().remove(0);
        search.filters.region_id = Some(7);
        search.filters.region_name = Some("SENTINEL-REGION".into());
        st.update_search(&search).unwrap();
        // a shop card as the site sends it: what of it becomes parameters is decided by the source
        let cards = json!({"data": {"cards": [{"id": "1", "title": "Ноутбук X", "brand": "Acme", "unitSalePrice": 250000, "shopLink": "/p/x-1/",
            "bestMerchant": "SENTINEL-MERCHANT", "bonusPrice": 111222, "deliveryDuration": "SENTINEL-DELIVERY", "discount": 33}]}});
        let attrs = crate::kaspi::shop::parse_cards(&cards.to_string()).unwrap().remove(0).attrs;
        add(&st, 1, "Ноутбук X", 250000.0);
        st.c()
            .execute(
                "UPDATE listings SET seller='SENTINEL-SELLER', business=1, created='2019-03-07T11:22:33Z', address='SENTINEL-ADDRESS', attrs=?1",
                [serde_json::to_string(&attrs).unwrap()],
            )
            .unwrap();
        let b = st.batch_start(&keys([1]), "t", false).unwrap();
        let mock = Mock::default();
        assert_eq!(step(&st, &mock).await, Some(Outcome::Analyzed(84)));
        assert_eq!(statuses(&st, b), ["done"]);
        let req = mock.asked.lock().unwrap()[0].clone();
        assert!(req.user.contains("Ноутбук X") && req.user.contains("\"local_analysis\"") && req.user.contains(crate::ai::CONTEXT_HINT), "{}", req.user);
        assert!(req.user.ends_with(&crate::ai::translate_line(crate::i18n::lang())), "the shared request builder");
        let data = req.listing.to_string();
        for absent in ["SENTINEL", "111222", "2019-03-07"] {
            assert!(!req.user.contains(absent) && !req.system.contains(absent) && !data.contains(absent), "{absent}: {data}");
        }
        for field in ["seller", "seller_type", "seller_is_business", "published", "created", "region", "address", "bonus", "delivery"] {
            assert!(!data.contains(&format!("\"{field}")), "{field}: {data}");
        }
    }
}
