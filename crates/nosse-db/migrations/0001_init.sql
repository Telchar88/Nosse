-- Każdy rekord ma UUID (v7) jako klucz główny, znaczniki czasu, skrót treści
-- i znacznik usunięcia (deleted_at), żeby porównanie odróżniało "usunięto" od "brakuje".

CREATE TABLE trees (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    modified_at TEXT NOT NULL,
    hash        TEXT NOT NULL,
    deleted_at  TEXT
);

CREATE TABLE persons (
    id                TEXT PRIMARY KEY,
    first_name        TEXT NOT NULL DEFAULT '',
    last_name         TEXT NOT NULL DEFAULT '',
    maiden_name       TEXT NOT NULL DEFAULT '',
    gender            TEXT NOT NULL DEFAULT 'Unknown',
    birth_date        TEXT NOT NULL DEFAULT '',
    birth_year        INTEGER,
    birth_place       TEXT NOT NULL DEFAULT '',
    birth_country     TEXT NOT NULL DEFAULT '',
    birth_voivodeship TEXT NOT NULL DEFAULT '',
    death_date        TEXT NOT NULL DEFAULT '',
    death_place       TEXT NOT NULL DEFAULT '',
    death_country     TEXT NOT NULL DEFAULT '',
    death_voivodeship TEXT NOT NULL DEFAULT '',
    death_cemetery    TEXT NOT NULL DEFAULT '',
    notes             TEXT NOT NULL DEFAULT '',
    created_at        TEXT NOT NULL,
    modified_at       TEXT NOT NULL,
    hash              TEXT NOT NULL,
    deleted_at        TEXT
);

-- Jedna osoba może należeć do wielu drzew. Folder osoby jest osobny w każdym drzewie.
CREATE TABLE tree_persons (
    id          TEXT PRIMARY KEY,
    tree_id     TEXT NOT NULL REFERENCES trees(id),
    person_id   TEXT NOT NULL REFERENCES persons(id),
    folder_path TEXT NOT NULL DEFAULT '',   -- względna do katalogu danych
    created_at  TEXT NOT NULL,
    modified_at TEXT NOT NULL,
    hash        TEXT NOT NULL,
    deleted_at  TEXT
);
CREATE UNIQUE INDEX ux_tree_persons ON tree_persons(tree_id, person_id) WHERE deleted_at IS NULL;

-- ParentChild: person1 = rodzic, person2 = dziecko. Spouse: person1 = mąż, person2 = żona.
CREATE TABLE relationships (
    id          TEXT PRIMARY KEY,
    person1_id  TEXT NOT NULL REFERENCES persons(id),
    person2_id  TEXT NOT NULL REFERENCES persons(id),
    kind        TEXT NOT NULL,
    date        TEXT NOT NULL DEFAULT '',
    place       TEXT NOT NULL DEFAULT '',
    notes       TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    modified_at TEXT NOT NULL,
    hash        TEXT NOT NULL,
    deleted_at  TEXT
);

CREATE TABLE residences (
    id          TEXT PRIMARY KEY,
    person_id   TEXT NOT NULL REFERENCES persons(id),
    address     TEXT NOT NULL DEFAULT '',
    city        TEXT NOT NULL DEFAULT '',
    country     TEXT NOT NULL DEFAULT '',
    latitude    REAL,
    longitude   REAL,
    date_from   TEXT NOT NULL DEFAULT '',
    date_to     TEXT NOT NULL DEFAULT '',
    reason      TEXT NOT NULL DEFAULT 'Unknown',
    created_at  TEXT NOT NULL,
    modified_at TEXT NOT NULL,
    hash        TEXT NOT NULL,
    deleted_at  TEXT
);

CREATE TABLE events (
    id          TEXT PRIMARY KEY,
    person_id   TEXT NOT NULL REFERENCES persons(id),
    kind        TEXT NOT NULL,
    date        TEXT NOT NULL DEFAULT '',
    place       TEXT NOT NULL DEFAULT '',
    notes       TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    modified_at TEXT NOT NULL,
    hash        TEXT NOT NULL,
    deleted_at  TEXT
);

CREATE TABLE media_files (
    id               TEXT PRIMARY KEY,
    person_id        TEXT NOT NULL REFERENCES persons(id),
    file_path        TEXT NOT NULL,          -- względna do katalogu danych
    kind             TEXT NOT NULL,          -- Photo / Document / Other
    description      TEXT NOT NULL DEFAULT '',
    date             TEXT NOT NULL DEFAULT '',
    certificate_type TEXT NOT NULL DEFAULT 'None',
    sha256           TEXT NOT NULL,
    size             INTEGER NOT NULL,
    created_at       TEXT NOT NULL,
    modified_at      TEXT NOT NULL,
    hash             TEXT NOT NULL,
    deleted_at       TEXT
);
