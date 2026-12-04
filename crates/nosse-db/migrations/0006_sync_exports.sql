-- Stan bazy w chwili eksportu paczki. Gdy paczka wróci od kopii tej bazy (zaimportowanej
-- z naszej paczki), służy jako wspólny punkt wyjścia do scalenia trójstronnego.
CREATE TABLE sync_exports (
    export_id  TEXT NOT NULL,
    table_name TEXT NOT NULL,
    record_id  TEXT NOT NULL,
    snapshot   TEXT NOT NULL,
    PRIMARY KEY (export_id, table_name, record_id)
);
CREATE TABLE sync_export_log (
    export_id  TEXT PRIMARY KEY,
    created_at TEXT NOT NULL
);
