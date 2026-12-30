-- 013: typed facts of real estate ads (rooms, area, floor…), read from the source's own parameters by key.
-- A missing value is NULL, never 0. Only ads of categories known to the program get a row (see realty::scope).
-- parser_version: lets a later release read the stored ads again after a parsing fix.
CREATE TABLE realty_facts(
  domain TEXT NOT NULL, listing_id INTEGER NOT NULL,
  deal TEXT NOT NULL CHECK(deal IN ('sale','rent_long','rent_daily')),
  property TEXT NOT NULL CHECK(property IN ('flat','house','room','commercial','land')),
  rooms INTEGER, area_m2 REAL,
  floor INTEGER, floors INTEGER, year_built INTEGER,
  building TEXT, market TEXT, renovation TEXT, housing_class TEXT,
  district TEXT, lat REAL, lon REAL,
  plot REAL,             -- land of a house, in units of 100 m²
  previous_price REAL,   -- as the site shows it next to a lowered price
  parser_version INTEGER NOT NULL,
  PRIMARY KEY(domain, listing_id));
CREATE INDEX idx_realty_segment ON realty_facts(deal, property, rooms);
