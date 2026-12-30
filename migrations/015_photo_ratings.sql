-- 015: what a model on this computer saw on the photos of a flat, asked for by the user one flat at a time.
-- The photos themselves are never stored. condition is NULL when the model could not tell.
CREATE TABLE photo_ratings(
  domain TEXT NOT NULL, listing_id INTEGER NOT NULL,
  condition INTEGER CHECK(condition BETWEEN 1 AND 10),
  kind TEXT NOT NULL,
  issues TEXT NOT NULL,           -- JSON list of keys, see realty::photos::ISSUES
  photos INTEGER NOT NULL, model TEXT NOT NULL, rated_at TEXT NOT NULL,
  PRIMARY KEY(domain, listing_id));
