-- Phase 5: favourites (shared by the GUI and Telegram) and "who asked" for on-demand AI analyses.
CREATE TABLE favorites(domain TEXT NOT NULL, listing_id INTEGER NOT NULL, added_at TEXT NOT NULL, PRIMARY KEY(domain, listing_id));
ALTER TABLE ai_queue ADD COLUMN notify_target INTEGER;   -- targets.id to answer when the analysis is ready
