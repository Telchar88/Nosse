-- Parytet z wersją Windows, część 2: dane badawcze (tropy, pytania, dziennik, lista do przejrzenia), komentarze,
-- księgi/skany, ramki i odciski twarzy oraz tabela `legacy_ids` (mapowanie dawnych Id z MSSQL na UUID).
-- Zmiany wyłącznie dodające. Wszystkie tabele (poza `legacy_ids`) mają kolumny standardowe i biorą udział w synchronizacji.
-- Kolumny osób/źródeł to zwykłe teksty z UUID, bez kluczy obcych (jak w wersji Windows).

CREATE TABLE research_leads (
    id TEXT PRIMARY KEY, person_id TEXT, text TEXT NOT NULL DEFAULT '', url TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL, modified_at TEXT NOT NULL, hash TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX ix_research_leads_person ON research_leads(person_id);

-- status: Open / Answered / Abandoned. Daty (utworzenia, zamknięcia) jako wolny tekst.
CREATE TABLE research_questions (
    id TEXT PRIMARY KEY, person_id TEXT, question TEXT NOT NULL DEFAULT '', status TEXT NOT NULL DEFAULT 'Open',
    answer TEXT NOT NULL DEFAULT '', created_on TEXT NOT NULL DEFAULT '', closed_on TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL, modified_at TEXT NOT NULL, hash TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX ix_research_questions_person ON research_questions(person_id);

-- Dziennik poszukiwań, także wyniki NEGATYWNE. outcome: NotFound / Found / Partial / Inconclusive.
CREATE TABLE research_log (
    id TEXT PRIMARY KEY, person_id TEXT, question_id TEXT, searched_on TEXT NOT NULL DEFAULT '',
    searched_where TEXT NOT NULL DEFAULT '', outcome TEXT NOT NULL DEFAULT 'NotFound', notes TEXT NOT NULL DEFAULT '', source_id TEXT,
    created_at TEXT NOT NULL, modified_at TEXT NOT NULL, hash TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX ix_research_log_person ON research_log(person_id);

-- Trwała lista do przejrzenia i naprawy. status: Open / Done / Ignored. origin: "kontrola" / "ręcznie".
CREATE TABLE review_items (
    id TEXT PRIMARY KEY, person_id TEXT, kind TEXT NOT NULL DEFAULT '', description TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'Open', origin TEXT NOT NULL DEFAULT '', notes TEXT NOT NULL DEFAULT '',
    created_on TEXT NOT NULL DEFAULT '', resolved_on TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL, modified_at TEXT NOT NULL, hash TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX ix_review_items_person ON review_items(person_id);

-- Komentarze do osób z autorem; origin/external_* wypełnia importer z programu siostrzanego (NogrodPublikator).
-- Indeks (origin, external_id) CELOWO nie jest unikalny (odtwarzanie kopii drzewa tworzy chwilowe duplikaty).
CREATE TABLE person_comments (
    id TEXT PRIMARY KEY, person_id TEXT, text TEXT NOT NULL DEFAULT '', author TEXT NOT NULL DEFAULT '',
    created_on TEXT NOT NULL DEFAULT '', updated_on TEXT NOT NULL DEFAULT '', origin TEXT NOT NULL DEFAULT '',
    external_id TEXT NOT NULL DEFAULT '', external_status TEXT NOT NULL DEFAULT '', external_version INTEGER, remark TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL, modified_at TEXT NOT NULL, hash TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX ix_person_comments_person ON person_comments(person_id);
CREATE INDEX ix_person_comments_origin ON person_comments(origin, external_id);

-- Ręczne ramki twarzy na zdjęciach; zdjęcie identyfikowane TREŚCIĄ (rozmiar + SHA-256), nie ścieżką.
CREATE TABLE photo_face_marks (
    id TEXT PRIMARY KEY, person_id TEXT, file_length INTEGER, file_hash TEXT NOT NULL DEFAULT '', file_name TEXT NOT NULL DEFAULT '',
    x INTEGER, y INTEGER, w INTEGER, h INTEGER,
    created_at TEXT NOT NULL, modified_at TEXT NOT NULL, hash TEXT NOT NULL, deleted_at TEXT
);

-- „Odciski twarzy” (wektory z modelu sieci neuronowej) — wspólne z programem do retuszu zdjęć. vector_b64 = float32 LE, base64.
CREATE TABLE face_embeddings (
    id TEXT PRIMARY KEY, person_id TEXT, model_name TEXT NOT NULL DEFAULT '', dim INTEGER, vector_b64 TEXT NOT NULL DEFAULT '',
    is_negative INTEGER, confirmed INTEGER, quality REAL, source_file TEXT NOT NULL DEFAULT '', face_box TEXT NOT NULL DEFAULT '',
    created_by TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL, modified_at TEXT NOT NULL, hash TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX ix_face_embeddings_person ON face_embeddings(person_id);

-- Księgi (katalogi ze skanami aktów), ich pliki i zakładki. Księgi nie należą do drzewa ani osoby.
CREATE TABLE scan_books (
    id TEXT PRIMARY KEY, folder_path TEXT NOT NULL DEFAULT '', name TEXT NOT NULL DEFAULT '', file_count INTEGER,
    last_file_name TEXT NOT NULL DEFAULT '', last_page INTEGER, last_opened_at TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL, modified_at TEXT NOT NULL, hash TEXT NOT NULL, deleted_at TEXT
);
CREATE TABLE scan_files (
    id TEXT PRIMARY KEY, book_id TEXT, file_name TEXT NOT NULL DEFAULT '', sort_index INTEGER, missing INTEGER,
    created_at TEXT NOT NULL, modified_at TEXT NOT NULL, hash TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX ix_scan_files_book ON scan_files(book_id);
-- kind: Stop ("skończyłem tutaj", jedna na księgę) / ToCheck ("wrócić tutaj", z notatką).
CREATE TABLE scan_bookmarks (
    id TEXT PRIMARY KEY, book_id TEXT, file_name TEXT NOT NULL DEFAULT '', page INTEGER, kind TEXT NOT NULL DEFAULT 'ToCheck',
    note TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL, modified_at TEXT NOT NULL, hash TEXT NOT NULL, deleted_at TEXT
);

-- Mapowanie dawnych identyfikatorów (np. z MSSQL) na UUID: pozwala dopełniać dane z tamtego źródła bez zgadywania.
-- Tabela LOKALNA: nie bierze udziału w synchronizacji ani w paczkach między komputerami (czyszczona w kopii `.genpak`).
CREATE TABLE legacy_ids (
    source TEXT NOT NULL, table_name TEXT NOT NULL, old_id INTEGER NOT NULL, uuid TEXT NOT NULL,
    PRIMARY KEY (source, table_name, old_id)
);
CREATE INDEX ix_legacy_ids_uuid ON legacy_ids(uuid);
