-- Miejsca zamieszkania jak w wersji Windows: ulica, numer domu, numer mieszkania, region.
ALTER TABLE residences RENAME COLUMN address TO street;
ALTER TABLE residences ADD COLUMN house_number TEXT NOT NULL DEFAULT '';
ALTER TABLE residences ADD COLUMN flat_number  TEXT NOT NULL DEFAULT '';
ALTER TABLE residences ADD COLUMN region       TEXT NOT NULL DEFAULT '';
