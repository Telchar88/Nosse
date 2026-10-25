-- Metadane bazy; `db_id` (UUID tej bazy) nadaje się przy pierwszym otwarciu.
-- Posłuży do rozpoznawania baz partnerskich w synchronizacji.
CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
