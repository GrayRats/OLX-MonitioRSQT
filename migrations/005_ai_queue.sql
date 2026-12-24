-- Phase 3: persistent analysis queue. `running` rows left behind by a crash are re-queued on startup.
CREATE TABLE ai_queue(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  domain TEXT NOT NULL, listing_id INTEGER NOT NULL,
  status TEXT NOT NULL DEFAULT 'queued' CHECK(status IN ('queued','running','failed')),
  reason TEXT NOT NULL DEFAULT 'new',          -- new | price_drop | manual | retry
  attempts INTEGER NOT NULL DEFAULT 0,
  error TEXT, not_before TEXT,                 -- RFC3339: retry back-off
  enqueued_at TEXT NOT NULL, started_at TEXT);
-- at most one active (queued/running) job per listing; failed rows are history
CREATE UNIQUE INDEX idx_ai_queue_active ON ai_queue(domain, listing_id) WHERE status IN ('queued','running');
CREATE INDEX idx_ai_queue_status ON ai_queue(status, not_before);
