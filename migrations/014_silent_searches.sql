-- 014: a silent search only collects ads for the statistics (the reference search of the real estate window):
-- while it has no chat it sends nothing, asks no AI, reports no missing chat, and stays out of the common lists.
ALTER TABLE searches ADD COLUMN silent INTEGER NOT NULL DEFAULT 0;
