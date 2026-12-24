-- Phase 2: listings workspace. AI table is filled by Phase 3; the view only reads it.
ALTER TABLE listings ADD COLUMN price_local REAL;
ALTER TABLE listings ADD COLUMN photos TEXT;           -- JSON array of image URLs
UPDATE listings SET price_local=price;
CREATE INDEX idx_listings_created ON listings(created);

CREATE TABLE ai_analysis(
  domain TEXT NOT NULL, listing_id INTEGER NOT NULL,
  score INTEGER NOT NULL CHECK(score BETWEEN 0 AND 100),
  verdict TEXT NOT NULL, summary TEXT NOT NULL DEFAULT '',
  pros TEXT NOT NULL DEFAULT '[]', risks TEXT NOT NULL DEFAULT '[]', hidden_costs TEXT NOT NULL DEFAULT '[]',
  cost_level TEXT NOT NULL DEFAULT 'low', confidence REAL NOT NULL DEFAULT 0,
  analyzed_at TEXT NOT NULL, model TEXT NOT NULL DEFAULT '', content_hash TEXT NOT NULL DEFAULT '',
  PRIMARY KEY(domain, listing_id));
CREATE INDEX idx_ai_score ON ai_analysis(score);

CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
