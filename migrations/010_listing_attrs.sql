-- 010: the ad's own parameters (rooms, area, floor, brand, memory…) as JSON [["name","value"],…]; NULL for listings seen before.
ALTER TABLE listings ADD COLUMN attrs TEXT;
