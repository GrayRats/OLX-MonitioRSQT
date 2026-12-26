-- 009: cache of the filter catalogue of each marketplace (category-dependent search attributes).
-- One row per marketplace; `body` is the parsed catalogue as JSON, refreshed from the API when older than a week.
CREATE TABLE filter_catalog(
  domain TEXT PRIMARY KEY,
  fetched_at TEXT NOT NULL,
  defs INTEGER NOT NULL,
  body TEXT NOT NULL);
