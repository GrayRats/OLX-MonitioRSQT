-- 008: diagnostics history, AI usage statistics, analysis metadata.
CREATE TABLE diag_events(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  fingerprint TEXT NOT NULL UNIQUE,
  category TEXT NOT NULL,            -- api | mcp | telegram
  kind TEXT NOT NULL,
  title TEXT NOT NULL,
  cause TEXT NOT NULL,
  steps TEXT NOT NULL DEFAULT '[]',
  status INTEGER,
  code TEXT NOT NULL DEFAULT '',
  endpoint TEXT NOT NULL DEFAULT '',
  stage TEXT NOT NULL DEFAULT '',
  service TEXT NOT NULL DEFAULT '',
  response TEXT NOT NULL DEFAULT '',
  first_at TEXT NOT NULL,
  last_at TEXT NOT NULL,
  count INTEGER NOT NULL DEFAULT 1);
CREATE INDEX idx_diag_last ON diag_events(last_at);

CREATE TABLE ai_usage(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  at TEXT NOT NULL,
  profile TEXT NOT NULL DEFAULT '',
  provider TEXT NOT NULL,
  model TEXT NOT NULL DEFAULT '',
  kind TEXT NOT NULL,                -- analyze | compare | test | benchmark
  ok INTEGER NOT NULL,
  ms INTEGER NOT NULL DEFAULT 0,
  prompt_tokens INTEGER,
  completion_tokens INTEGER,
  error_kind TEXT NOT NULL DEFAULT '',
  cost REAL);
CREATE INDEX idx_ai_usage_at ON ai_usage(at);

-- what produced an analysis: provider, profile, model parameters, duration (JSON)
ALTER TABLE ai_analysis ADD COLUMN meta TEXT NOT NULL DEFAULT '';
