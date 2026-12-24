-- Phase 1: multi-domain filters, reference data caches, richer listings.
ALTER TABLE searches ADD COLUMN filters TEXT NOT NULL DEFAULT '{}';
ALTER TABLE listings ADD COLUMN domain TEXT;
ALTER TABLE listings ADD COLUMN state TEXT;
ALTER TABLE listings ADD COLUMN exchange INTEGER;      -- NULL = unknown
ALTER TABLE listings ADD COLUMN business INTEGER;      -- NULL = unknown
ALTER TABLE listings ADD COLUMN seller TEXT;
ALTER TABLE listings ADD COLUMN description TEXT;
ALTER TABLE listings ADD COLUMN photo TEXT;
ALTER TABLE listings ADD COLUMN last_seen TEXT;
UPDATE listings SET domain=(SELECT domain FROM searches s WHERE s.id=listings.search_id), last_seen=first_seen;

-- Reference ids are per-domain: the primary key always includes the domain.
CREATE TABLE cities(
  domain TEXT NOT NULL, id INTEGER NOT NULL, name TEXT NOT NULL,
  region_id INTEGER, region TEXT, lat REAL, lon REAL,
  PRIMARY KEY(domain, id));
CREATE INDEX idx_cities_name ON cities(domain, name COLLATE NOCASE);
CREATE TABLE categories(
  domain TEXT NOT NULL, id INTEGER NOT NULL, parent_id INTEGER,
  name TEXT NOT NULL, path TEXT NOT NULL, depth INTEGER NOT NULL,
  PRIMARY KEY(domain, id));
CREATE INDEX idx_categories_parent ON categories(domain, parent_id);
CREATE INDEX idx_categories_name ON categories(domain, name COLLATE NOCASE);
CREATE TABLE refs_meta(domain TEXT NOT NULL, kind TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY(domain, kind));

CREATE INDEX idx_searches_domain ON searches(domain);
CREATE INDEX idx_listings_listing_id ON listings(listing_id);
CREATE INDEX idx_listings_domain ON listings(domain, listing_id);
