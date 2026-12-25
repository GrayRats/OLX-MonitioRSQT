-- 007: per-listing workflow status and soft delete.
-- `status` is a user-managed marker (none/watch/passed/sold) set in bulk from the GUI;
-- `hidden` excludes a listing from searches and the main list without deleting its history.
ALTER TABLE listings ADD COLUMN status TEXT NOT NULL DEFAULT 'none';
ALTER TABLE listings ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;