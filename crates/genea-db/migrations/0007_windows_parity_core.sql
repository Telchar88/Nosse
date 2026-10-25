-- Parytet z wersją Windows, część 1 (migracja z MSSQL): adresy urodzenia i zgonu, szczegóły miejsc zamieszkania,
-- źródła, świadkowie/rodzice chrzestni oraz powiązanie faktów ze źródłem.
-- Zmiany wyłącznie dodające (stare bazy po migracji nadal się otwierają).
ALTER TABLE trees ADD COLUMN description TEXT NOT NULL DEFAULT '';

ALTER TABLE persons ADD COLUMN birth_street       TEXT NOT NULL DEFAULT '';
ALTER TABLE persons ADD COLUMN birth_house_number TEXT NOT NULL DEFAULT '';
ALTER TABLE persons ADD COLUMN birth_flat_number  TEXT NOT NULL DEFAULT '';
ALTER TABLE persons ADD COLUMN death_street       TEXT NOT NULL DEFAULT '';
ALTER TABLE persons ADD COLUMN death_house_number TEXT NOT NULL DEFAULT '';
ALTER TABLE persons ADD COLUMN death_flat_number  TEXT NOT NULL DEFAULT '';

ALTER TABLE residences ADD COLUMN year_from      INTEGER;
ALTER TABLE residences ADD COLUMN year_to        INTEGER;
ALTER TABLE residences ADD COLUMN reason_details TEXT NOT NULL DEFAULT '';
ALTER TABLE residences ADD COLUMN notes          TEXT NOT NULL DEFAULT '';
ALTER TABLE residences ADD COLUMN source_id      TEXT;      -- id z tabeli sources (bez klucza obcego, jak w wersji Windows)

ALTER TABLE events        ADD COLUMN source_id TEXT;
ALTER TABLE relationships ADD COLUMN source_id TEXT;

-- Źródło informacji (akt, dokument, strona WWW). person_id opcjonalne (źródło może należeć do osoby, od której zaczęto).
-- file_path: ścieżka względna do katalogu danych, a dla skanów spoza niego (np. księgi parafialne) pełna ścieżka tekstem.
CREATE TABLE sources (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL DEFAULT '',
    kind        TEXT NOT NULL DEFAULT 'Other',
    file_path   TEXT NOT NULL DEFAULT '',
    url         TEXT NOT NULL DEFAULT '',
    notes       TEXT NOT NULL DEFAULT '',
    person_id   TEXT,
    repository  TEXT NOT NULL DEFAULT '',
    reference   TEXT NOT NULL DEFAULT '',
    accessed_at TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    modified_at TEXT NOT NULL,
    hash        TEXT NOT NULL,
    deleted_at  TEXT
);

-- Uczestnik faktu: rodzic chrzestny / świadek ślubu. Osoba z bazy (person_id) ALBO samo imię (name).
-- Dotyczy zdarzenia (event_id) albo małżeństwa (relationship_id). Bez kluczy obcych (jak w Windows).
CREATE TABLE event_participants (
    id              TEXT PRIMARY KEY,
    role            TEXT NOT NULL,
    person_id       TEXT,
    name            TEXT NOT NULL DEFAULT '',
    event_id        TEXT,
    relationship_id TEXT,
    notes           TEXT NOT NULL DEFAULT '',
    created_at      TEXT NOT NULL,
    modified_at     TEXT NOT NULL,
    hash            TEXT NOT NULL,
    deleted_at      TEXT
);
CREATE INDEX ix_event_participants_event ON event_participants(event_id);
CREATE INDEX ix_event_participants_rel   ON event_participants(relationship_id);
CREATE INDEX ix_sources_person           ON sources(person_id);