-- 012: how far every request of a search has been read, what the user has opened, details read on request, batches of analyses.
-- status: open (has more pages), waiting (retry_at), complete, limited (the site shows no more), failed (needs the user).
-- A result list the site cuts off is read again in price ranges: such a row has base = qkey of the whole request.
CREATE TABLE search_loads(
  search_id INTEGER NOT NULL REFERENCES searches(id) ON DELETE CASCADE,
  qkey TEXT NOT NULL,             -- hash of the request
  base TEXT NOT NULL,
  label TEXT NOT NULL,
  price_from REAL, price_to REAL,
  next_offset INTEGER NOT NULL DEFAULT 0,
  scanned INTEGER NOT NULL DEFAULT 0,   -- results read on the site, before the local filters
  matched INTEGER NOT NULL DEFAULT 0,   -- listings this request added
  total INTEGER,                        -- as reported by the site
  oldest TEXT,                          -- date of the oldest result read
  status TEXT NOT NULL DEFAULT 'open',
  split INTEGER NOT NULL DEFAULT 0,     -- 1: price ranges were made of it, or cannot be made
  attempts INTEGER NOT NULL DEFAULT 0,
  retry_at TEXT, error TEXT, updated_at TEXT,
  PRIMARY KEY(search_id, qkey));
-- The positions in searches.paging skipped listings (promoted ads were counted as results): they are not carried over.
UPDATE searches SET paging=NULL;
-- Listings the background loading should reach; the last check without an error.
ALTER TABLE searches ADD COLUMN load_target INTEGER NOT NULL DEFAULT 0;
ALTER TABLE searches ADD COLUMN last_ok TEXT;

ALTER TABLE listings ADD COLUMN refreshed TEXT;     -- when the seller renewed the ad
ALTER TABLE listings ADD COLUMN views INTEGER;
ALTER TABLE listings ADD COLUMN seller_since TEXT;
ALTER TABLE listing_meta ADD COLUMN viewed_at TEXT;

-- Product page, reviews and offers of Kaspi Shop, read on request.
CREATE TABLE product_cache(
  domain TEXT NOT NULL, listing_id INTEGER NOT NULL,
  kind TEXT NOT NULL,             -- product, reviews, offers
  json TEXT NOT NULL, fetched_at TEXT NOT NULL,
  PRIMARY KEY(domain, listing_id, kind));

CREATE TABLE ai_batches(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  title TEXT NOT NULL,
  keys TEXT NOT NULL,             -- JSON list of listing keys
  created_at TEXT NOT NULL);
