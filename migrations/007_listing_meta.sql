-- 007: per-listing workflow status and exclusion, global across searches (like favourites).
-- status: new / watch / contacted / rejected / done; a missing row means "new" and not excluded.
-- excluded=1: the listing is hidden from every list and ignored by searches from now on (history stays).
CREATE TABLE listing_meta(
  domain TEXT NOT NULL, listing_id INTEGER NOT NULL,
  status TEXT NOT NULL DEFAULT 'new' CHECK(status IN ('new','watch','contacted','rejected','done')),
  excluded INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL,
  PRIMARY KEY(domain, listing_id));
CREATE INDEX idx_listing_meta_excluded ON listing_meta(excluded);
