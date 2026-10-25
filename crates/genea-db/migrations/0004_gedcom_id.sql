-- Identyfikator osoby z pliku GEDCOM (np. "I12"), w obrębie drzewa. Służy do pomijania
-- osób już zaimportowanych do tego samego drzewa przy ponownym imporcie.
ALTER TABLE tree_persons ADD COLUMN gedcom_id TEXT NOT NULL DEFAULT '';
CREATE INDEX ix_tree_persons_gedcom ON tree_persons(tree_id, gedcom_id) WHERE gedcom_id <> '';
