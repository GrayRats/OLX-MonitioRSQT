-- Villages share names (e.g. several "Алмалы"); the municipality tells them apart in the picker.
ALTER TABLE cities ADD COLUMN municipality TEXT;
