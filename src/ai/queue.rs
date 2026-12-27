//! Persistent analysis queue + storage of results (all in SQLite, so a restart loses nothing).
use super::scoring::Analysis;
use crate::store::Store;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

pub const MAX_ATTEMPTS: i64 = 3;
/// Retry back-off: 30 s, 60 s, 120 s…
pub fn backoff_secs(attempt: i64) -> i64 {
    30 * (1_i64 << (attempt - 1).clamp(0, 6))
}

/// Older analyses kept per listing.
pub const HISTORY_LIMIT: i64 = 20;

/// An analysis that a newer one replaced.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PastAnalysis {
    pub score: i64,
    pub verdict: String,
    pub summary: String,
    pub analyzed_at: String,
    pub model: String,
}

const ANALYSIS_COLS: &str = "domain,listing_id,score,verdict,summary,pros,risks,hidden_costs,cost_level,confidence,analyzed_at,model,meta";

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Job {
    pub id: i64,
    pub domain: String,
    pub listing_id: i64,
    pub status: String,
    pub reason: String,
    pub attempts: i64,
    pub error: Option<String>,
    pub title: Option<String>,
    /// `targets.id` to answer when an on-demand analysis (e.g. from Telegram) is ready.
    pub notify_target: Option<i64>,
}

fn row_job(r: &rusqlite::Row) -> rusqlite::Result<Job> {
    Ok(Job { id: r.get(0)?, domain: r.get(1)?, listing_id: r.get(2)?, status: r.get(3)?, reason: r.get(4)?, attempts: r.get(5)?, error: r.get(6)?, title: r.get(7)?, notify_target: r.get(8)? })
}

const JOB_COLS: &str = "q.id,q.domain,q.listing_id,q.status,q.reason,q.attempts,q.error,
  (SELECT l.title FROM listings l WHERE l.domain IS q.domain AND l.listing_id=q.listing_id ORDER BY l.rowid DESC LIMIT 1), q.notify_target";

impl Store {
    /// Queue a listing. Returns false when it is already queued/running (no double analysis).
    pub fn ai_enqueue(&self, domain: &str, listing_id: i64, reason: &str) -> Result<bool> {
        self.ai_enqueue_for(domain, listing_id, reason, None)
    }

    /// Like [`ai_enqueue`](Self::ai_enqueue); `notify` is the chat to answer. If the listing is already
    /// queued, the chat is attached to the existing job (so a second asker still gets the result).
    pub fn ai_enqueue_for(&self, domain: &str, listing_id: i64, reason: &str, notify: Option<i64>) -> Result<bool> {
        Ok(self.ai_enqueue_job(domain, listing_id, reason, notify)?.1)
    }

    /// [`ai_enqueue_for`](Self::ai_enqueue_for) that also returns the id of the active job (new or already there),
    /// read under the same lock so that the engine cannot finish the job in between.
    pub(crate) fn ai_enqueue_job(&self, domain: &str, listing_id: i64, reason: &str, notify: Option<i64>) -> Result<(i64, bool)> {
        let c = self.c();
        let n = c.execute(
            "INSERT OR IGNORE INTO ai_queue(domain,listing_id,reason,enqueued_at,notify_target) VALUES(?1,?2,?3,?4,?5)",
            params![domain, listing_id, reason, now(), notify],
        )?;
        if n == 0 && notify.is_some() {
            c.execute(
                "UPDATE ai_queue SET notify_target=?3 WHERE domain=?1 AND listing_id=?2 AND status IN ('queued','running') AND notify_target IS NULL",
                params![domain, listing_id, notify],
            )?;
        }
        let id = c.query_row("SELECT id FROM ai_queue WHERE domain=?1 AND listing_id=?2 AND status IN ('queued','running')", params![domain, listing_id], |r| r.get(0))?;
        Ok((id, n > 0))
    }

    /// Atomically take the oldest due job and mark it running (attempt counter +1).
    pub fn ai_claim_next(&self) -> Result<Option<Job>> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let t = now();
        let job = tx
            .query_row(
                &format!("SELECT {JOB_COLS} FROM ai_queue q WHERE q.status='queued' AND (q.not_before IS NULL OR q.not_before<=?1) ORDER BY q.id LIMIT 1"),
                [&t],
                row_job,
            )
            .optional()?;
        let Some(mut job) = job else { return Ok(None) };
        tx.execute("UPDATE ai_queue SET status='running', attempts=attempts+1, started_at=?2, error=NULL WHERE id=?1", params![job.id, t])?;
        job.status = "running".into();
        job.attempts += 1;
        tx.commit()?;
        Ok(Some(job))
    }

    pub fn ai_complete(&self, job_id: i64) -> Result<()> {
        self.c().execute("DELETE FROM ai_queue WHERE id=?1", [job_id])?;
        Ok(())
    }

    /// Record a failure: back to the queue with a delay, or `failed` once attempts are exhausted (then `true`).
    pub fn ai_fail(&self, job_id: i64, error: &str) -> Result<bool> {
        let max_attempts = i64::from(super::AiSettings::load(self).retries); // read before locking: the store has one connection
        let c = self.c();
        let attempts: i64 = c.query_row("SELECT attempts FROM ai_queue WHERE id=?1", [job_id], |r| r.get(0))?;
        let error: String = error.chars().take(400).collect();
        if attempts >= max_attempts {
            c.execute("UPDATE ai_queue SET status='failed', error=?2 WHERE id=?1", params![job_id, error])?;
        } else {
            let nb = (chrono::Utc::now() + chrono::Duration::seconds(backoff_secs(attempts))).to_rfc3339();
            c.execute("UPDATE ai_queue SET status='queued', error=?2, not_before=?3 WHERE id=?1", params![job_id, error, nb])?;
        }
        Ok(attempts >= max_attempts)
    }

    /// After a crash/restart: jobs that were `running` go back to `queued` (their attempt stays counted).
    pub fn ai_recover_running(&self) -> Result<usize> {
        Ok(self.c().execute("UPDATE ai_queue SET status='queued', not_before=NULL WHERE status='running'", [])?)
    }

    pub fn ai_jobs(&self, limit: i64) -> Result<Vec<Job>> {
        let c = self.c();
        let mut s = c.prepare(&format!(
            "SELECT {JOB_COLS} FROM ai_queue q ORDER BY CASE q.status WHEN 'running' THEN 0 WHEN 'queued' THEN 1 ELSE 2 END, q.id DESC LIMIT ?1"
        ))?;
        let v = s.query_map([limit], row_job)?.collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }

    pub fn ai_retry_failed(&self) -> Result<usize> {
        Ok(self.c().execute("UPDATE ai_queue SET status='queued', attempts=0, not_before=NULL, error=NULL WHERE status='failed'", [])?)
    }
    pub fn ai_clear_failed(&self) -> Result<usize> {
        Ok(self.c().execute("DELETE FROM ai_queue WHERE status='failed'", [])?)
    }

    /// Store the current analysis of a listing; a different one it replaces moves to the history.
    pub fn ai_save(&self, domain: &str, listing_id: i64, a: &Analysis, content_hash: &str) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        tx.execute(
            &format!("INSERT INTO ai_analysis_history({ANALYSIS_COLS}) SELECT {ANALYSIS_COLS} FROM ai_analysis WHERE domain=?1 AND listing_id=?2 AND analyzed_at<>?3"),
            params![domain, listing_id, a.analyzed_at],
        )?;
        tx.execute(
            "DELETE FROM ai_analysis_history WHERE domain=?1 AND listing_id=?2
             AND id NOT IN (SELECT id FROM ai_analysis_history WHERE domain=?1 AND listing_id=?2 ORDER BY id DESC LIMIT ?3)",
            params![domain, listing_id, HISTORY_LIMIT],
        )?;
        // `meta` belongs to one analysis: a new one starts without it until `ai_set_meta`
        tx.execute(
            "INSERT INTO ai_analysis(domain,listing_id,score,verdict,summary,pros,risks,hidden_costs,cost_level,confidence,analyzed_at,model,content_hash)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(domain,listing_id) DO UPDATE SET score=?3,verdict=?4,summary=?5,pros=?6,risks=?7,hidden_costs=?8,cost_level=?9,confidence=?10,analyzed_at=?11,model=?12,content_hash=?13,
                meta=CASE WHEN analyzed_at=?11 THEN meta ELSE '' END",
            params![
                domain,
                listing_id,
                a.score,
                a.verdict,
                a.summary,
                serde_json::to_string(&a.pros)?,
                serde_json::to_string(&a.risks)?,
                serde_json::to_string(&a.hidden_costs)?,
                a.cost_level,
                a.confidence,
                a.analyzed_at,
                a.model,
                content_hash
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Earlier analyses of a listing, newest first (the current one is not among them).
    pub fn ai_history(&self, domain: &str, listing_id: i64, limit: i64) -> Result<Vec<PastAnalysis>> {
        let c = self.c();
        let mut s = c.prepare("SELECT score,verdict,summary,analyzed_at,model FROM ai_analysis_history WHERE domain=?1 AND listing_id=?2 ORDER BY id DESC LIMIT ?3")?;
        let v = s
            .query_map(params![domain, listing_id, limit], |r| Ok(PastAnalysis { score: r.get(0)?, verdict: r.get(1)?, summary: r.get(2)?, analyzed_at: r.get(3)?, model: r.get(4)? }))?
            .collect::<std::result::Result<_, _>>()?;
        Ok(v)
    }

    /// What produced the stored analysis (provider, profile, parameters, duration) as JSON.
    pub fn ai_set_meta(&self, domain: &str, listing_id: i64, meta: &str) -> Result<()> {
        self.c().execute("UPDATE ai_analysis SET meta=?3 WHERE domain=?1 AND listing_id=?2", params![domain, listing_id, meta])?;
        Ok(())
    }

    /// `(content_hash, model)` of the stored analysis, if any (cache key).
    pub fn ai_cached(&self, domain: &str, listing_id: i64) -> Result<Option<(String, String)>> {
        Ok(self
            .c()
            .query_row("SELECT content_hash, model FROM ai_analysis WHERE domain=?1 AND listing_id=?2", params![domain, listing_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    }

    pub fn ai_queue_counts(&self) -> Result<(i64, i64, i64)> {
        let c = self.c();
        let n = |st: &str| -> rusqlite::Result<i64> { c.query_row("SELECT COUNT(*) FROM ai_queue WHERE status=?1", [st], |r| r.get(0)) };
        Ok((n("queued")?, n("running")?, n("failed")?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analysis(score: i64) -> Analysis {
        Analysis { score, verdict: "good".into(), summary: "s".into(), pros: vec!["p".into()], risks: vec![], hidden_costs: vec![], cost_level: "low".into(), confidence: 0.8, analyzed_at: "2026-12-25T00:00:00Z".into(), model: "m".into() }
    }

    #[test]
    fn one_active_job_per_listing() {
        let st = Store::memory().unwrap();
        assert!(st.ai_enqueue("olx.pl", 1, "new").unwrap());
        assert!(!st.ai_enqueue("olx.pl", 1, "manual").unwrap(), "already queued");
        assert!(st.ai_enqueue("olx.kz", 1, "new").unwrap(), "other marketplace is a different listing");
        let j = st.ai_claim_next().unwrap().unwrap();
        assert_eq!((j.listing_id, j.status.as_str(), j.attempts), (1, "running", 1));
        assert!(!st.ai_enqueue("olx.pl", 1, "manual").unwrap(), "still running → no concurrent analysis");
        st.ai_complete(j.id).unwrap();
        assert!(st.ai_enqueue("olx.pl", 1, "manual").unwrap(), "can be queued again once finished");
    }

    #[test]
    fn answer_target_is_remembered_and_attached_to_an_existing_job() {
        let st = Store::memory().unwrap();
        assert!(st.ai_enqueue_for("olx.pl", 1, "manual", Some(7)).unwrap());
        assert_eq!(st.ai_claim_next().unwrap().unwrap().notify_target, Some(7));
        st.ai_enqueue("olx.pl", 2, "new").unwrap();
        assert!(!st.ai_enqueue_for("olx.pl", 2, "manual", Some(9)).unwrap(), "no second job…");
        assert_eq!(st.ai_claim_next().unwrap().unwrap().notify_target, Some(9), "…but the asker is attached to the existing one");
    }

    #[test]
    fn claim_is_fifo_and_exclusive() {
        let st = Store::memory().unwrap();
        for i in 1..=3 {
            st.ai_enqueue("olx.pl", i, "new").unwrap();
        }
        let ids: Vec<i64> = (0..3).map(|_| st.ai_claim_next().unwrap().unwrap().listing_id).collect();
        assert_eq!(ids, vec![1, 2, 3]);
        assert!(st.ai_claim_next().unwrap().is_none(), "nothing left to claim");
        assert_eq!(st.ai_queue_counts().unwrap(), (0, 3, 0));
    }

    #[test]
    fn failures_back_off_then_stick() {
        let st = Store::memory().unwrap();
        st.ai_enqueue("olx.pl", 1, "new").unwrap();
        let j = st.ai_claim_next().unwrap().unwrap();
        st.ai_fail(j.id, "boom").unwrap();
        assert!(st.ai_claim_next().unwrap().is_none(), "delayed by back-off");
        assert_eq!(st.ai_queue_counts().unwrap(), (1, 0, 0));
        // exhaust attempts by hand-rolling the claim cycle without waiting for the back-off
        for attempt in 2..=MAX_ATTEMPTS {
            st.c().execute("UPDATE ai_queue SET not_before=NULL", []).unwrap();
            let j = st.ai_claim_next().unwrap().unwrap();
            assert_eq!(j.attempts, attempt);
            st.ai_fail(j.id, "boom").unwrap();
        }
        assert_eq!(st.ai_queue_counts().unwrap(), (0, 0, 1));
        let failed = &st.ai_jobs(10).unwrap()[0];
        assert_eq!((failed.status.as_str(), failed.error.as_deref()), ("failed", Some("boom")));
        // a failed job does not block a new request; retry puts it back
        assert!(st.ai_enqueue("olx.pl", 1, "manual").unwrap());
        assert_eq!(backoff_secs(1), 30);
        assert_eq!(backoff_secs(3), 120);
    }

    #[test]
    fn running_jobs_are_recovered_after_restart() {
        let st = Store::memory().unwrap();
        st.ai_enqueue("olx.pl", 1, "new").unwrap();
        st.ai_enqueue("olx.pl", 2, "new").unwrap();
        st.ai_claim_next().unwrap();
        assert_eq!(st.ai_queue_counts().unwrap(), (1, 1, 0));
        assert_eq!(st.ai_recover_running().unwrap(), 1);
        assert_eq!(st.ai_queue_counts().unwrap(), (2, 0, 0));
        assert_eq!(st.ai_claim_next().unwrap().unwrap().listing_id, 1, "recovered job keeps its place");
    }

    #[test]
    fn results_are_upserted_and_cache_key_is_readable() {
        let st = Store::memory().unwrap();
        assert!(st.ai_cached("olx.pl", 1).unwrap().is_none());
        st.ai_save("olx.pl", 1, &analysis(70), "h1").unwrap();
        st.ai_save("olx.pl", 1, &analysis(90), "h2").unwrap();
        assert_eq!(st.ai_cached("olx.pl", 1).unwrap(), Some(("h2".into(), "m".into())));
        let n: i64 = st.c().query_row("SELECT COUNT(*) FROM ai_analysis", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "one analysis per listing");
    }

    #[test]
    fn replaced_analyses_move_to_the_history_with_their_meta() {
        let st = Store::memory().unwrap();
        let at = |i: i64| Analysis { analyzed_at: format!("2026-12-25T00:{i:02}:00Z"), ..analysis(i) };
        let current_meta = || st.c().query_row("SELECT meta FROM ai_analysis WHERE listing_id=1", [], |r| r.get::<_, Option<String>>(0)).unwrap();
        st.ai_save("olx.pl", 1, &at(1), "h").unwrap();
        st.ai_set_meta("olx.pl", 1, "meta 1").unwrap();
        st.ai_save("olx.pl", 1, &at(1), "h").unwrap();
        assert!(st.ai_history("olx.pl", 1, 50).unwrap().is_empty(), "the same analysis saved again is not history");
        assert_eq!(current_meta().as_deref(), Some("meta 1"));
        st.ai_save("olx.pl", 1, &at(2), "h").unwrap();
        assert_eq!(current_meta().as_deref(), Some(""), "the old meta does not describe the new analysis");
        let past = st.ai_history("olx.pl", 1, 50).unwrap();
        assert_eq!(past, vec![PastAnalysis { score: 1, verdict: "good".into(), summary: "s".into(), analyzed_at: at(1).analyzed_at, model: "m".into() }]);
        let meta: String = st.c().query_row("SELECT meta FROM ai_analysis_history", [], |r| r.get(0)).unwrap();
        assert_eq!(meta, "meta 1");

        st.ai_save("olx.kz", 1, &at(1), "h").unwrap();
        st.ai_save("olx.kz", 1, &at(2), "h").unwrap();
        for i in 3..=30 {
            st.ai_save("olx.pl", 1, &at(i), "h").unwrap();
        }
        let past = st.ai_history("olx.pl", 1, 50).unwrap();
        assert_eq!((past.len(), past[0].score, past[19].score), (20, 29, 10), "newest first, the oldest are dropped");
        assert_eq!(st.ai_history("olx.pl", 1, 3).unwrap().len(), 3);
        assert_eq!(st.ai_history("olx.kz", 1, 50).unwrap().len(), 1, "other listings keep theirs");
    }

    #[test]
    fn the_card_carries_earlier_analyses_and_the_address() {
        let st = crate::listings::test_fixture();
        st.c().execute("UPDATE listings SET address='Mokotów' WHERE listing_id=2", []).unwrap();
        // the fixture already holds an analysis of this listing with score 92
        st.ai_save("olx.pl", 2, &analysis(40), "h").unwrap();
        let card = st.listing_details("olx.pl", 2).unwrap().unwrap();
        let v: serde_json::Value = serde_json::from_str(&crate::gui_table::card_json(&card, &Default::default())).unwrap();
        assert_eq!(v["address"], "Mokotów");
        assert_eq!((v["row"]["ai"]["score"].as_i64(), v["ai_history"].as_array().unwrap().len()), (Some(40), 1));
        assert_eq!((v["ai_history"][0]["score"].as_i64(), v["ai_history"][0]["summary"].as_str()), (Some(92), Some("Кратко")));
    }

    #[test]
    fn retry_and_clear_failed() {
        let st = Store::memory().unwrap();
        st.ai_enqueue("olx.pl", 1, "new").unwrap();
        for _ in 0..MAX_ATTEMPTS {
            st.c().execute("UPDATE ai_queue SET not_before=NULL", []).unwrap();
            let j = st.ai_claim_next().unwrap().unwrap();
            st.ai_fail(j.id, "x").unwrap();
        }
        assert_eq!(st.ai_retry_failed().unwrap(), 1);
        assert_eq!(st.ai_queue_counts().unwrap(), (1, 0, 0));
        st.ai_claim_next().unwrap();
        st.ai_fail(1, "x").unwrap();
        assert_eq!(st.ai_clear_failed().unwrap(), 0);
    }
}
