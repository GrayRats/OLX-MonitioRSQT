-- 011: result paging, saved comparisons, earlier AI analyses, sent notifications.
-- paging: JSON list with the next offset of every request of the search (null = that request has no more pages); NULL = unknown.
ALTER TABLE searches ADD COLUMN paging TEXT;
-- address: district or street, when the ad states it. detailed=1: the ad's own page was read already.
ALTER TABLE listings ADD COLUMN address TEXT;
ALTER TABLE listings ADD COLUMN detailed INTEGER NOT NULL DEFAULT 0;

-- Every finished comparison is one row and is never changed: the newest row of a set_key is the current report,
-- the older ones are its history. The current analysis of a single listing stays in ai_analysis.
CREATE TABLE comparisons(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  set_key TEXT NOT NULL,          -- sorted listing keys: the same listings in any order are the same set
  created_at TEXT NOT NULL,
  lang TEXT NOT NULL,
  provider TEXT NOT NULL, model TEXT NOT NULL,
  data_hash TEXT NOT NULL,        -- of the compared data: tells whether the listings changed since
  source TEXT NOT NULL,           -- JSON exactly as it was sent to the model
  result TEXT NOT NULL);
CREATE INDEX idx_comparisons_set ON comparisons(set_key, id);
CREATE TABLE comparison_items(
  comparison_id INTEGER NOT NULL REFERENCES comparisons(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,      -- number of the listing in the report, from 1
  domain TEXT NOT NULL, listing_id INTEGER NOT NULL,
  title TEXT NOT NULL, url TEXT NOT NULL, price REAL, currency TEXT,
  PRIMARY KEY(comparison_id, position));
CREATE INDEX idx_comparison_items_listing ON comparison_items(domain, listing_id);

-- An analysis replaced by a newer one moves here.
CREATE TABLE ai_analysis_history(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  domain TEXT NOT NULL, listing_id INTEGER NOT NULL,
  score INTEGER NOT NULL, verdict TEXT NOT NULL, summary TEXT NOT NULL,
  pros TEXT NOT NULL, risks TEXT NOT NULL, hidden_costs TEXT NOT NULL,
  cost_level TEXT NOT NULL, confidence REAL NOT NULL,
  analyzed_at TEXT NOT NULL, model TEXT NOT NULL, meta TEXT);
CREATE INDEX idx_ai_history_listing ON ai_analysis_history(domain, listing_id, id);

-- Notifications already in a chat, so that a finished analysis can be added to the message instead of sending another one.
CREATE TABLE tg_messages(
  chat_id INTEGER NOT NULL, message_id INTEGER NOT NULL,
  bot_id INTEGER NOT NULL,
  domain TEXT NOT NULL, listing_id INTEGER NOT NULL,
  has_photo INTEGER NOT NULL DEFAULT 0,
  headline TEXT NOT NULL DEFAULT '',
  sent_at TEXT NOT NULL,
  PRIMARY KEY(bot_id, chat_id, message_id));
CREATE INDEX idx_tg_messages_listing ON tg_messages(domain, listing_id);
