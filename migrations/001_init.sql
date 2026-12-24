CREATE TABLE IF NOT EXISTS bots(
  id INTEGER PRIMARY KEY,            -- numeric Telegram bot id (token prefix)
  name TEXT NOT NULL, username TEXT, token TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1);
CREATE TABLE IF NOT EXISTS targets(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  bot_id INTEGER NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  chat_id INTEGER NOT NULL, title TEXT NOT NULL DEFAULT '',
  approved INTEGER NOT NULL DEFAULT 0,
  UNIQUE(bot_id, chat_id));
CREATE TABLE IF NOT EXISTS searches(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL, domain TEXT NOT NULL, query TEXT NOT NULL,
  min_price REAL, max_price REAL,
  city_id INTEGER, city_name TEXT, distance INTEGER, category_id INTEGER,
  sort TEXT NOT NULL DEFAULT 'newest',
  exclude TEXT NOT NULL DEFAULT '',
  interval_s INTEGER NOT NULL DEFAULT 300,
  notify_drops INTEGER NOT NULL DEFAULT 1,
  active INTEGER NOT NULL DEFAULT 1,
  target_id INTEGER REFERENCES targets(id) ON DELETE SET NULL,
  seeded_at TEXT,                    -- NULL until the first (silent) run completed
  last_run TEXT, last_error TEXT, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS listings(
  search_id INTEGER NOT NULL REFERENCES searches(id) ON DELETE CASCADE,
  listing_id INTEGER NOT NULL,
  title TEXT NOT NULL, url TEXT NOT NULL, price REAL, currency TEXT, city TEXT, created TEXT,
  first_seen TEXT NOT NULL, notified INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(search_id, listing_id));
CREATE TABLE IF NOT EXISTS price_history(
  search_id INTEGER NOT NULL, listing_id INTEGER NOT NULL, price REAL, at TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS idx_ph ON price_history(search_id, listing_id);
