// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use std::path::Path;

use chrono::Utc;
use genea_core::{FamilyMember, Gender, MediaFile, Person, Relation, RelationKind, Residence, Tree};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::migrate;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("błąd bazy danych: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("{0}")]
    Invalid(String),
    /// Baza ma nowszy schemat niż ten program (otwierała ją nowsza wersja). `Db::open_with(.., true)` otwiera ją mimo to.
    #[error("Baza ma nowszy schemat (v{0}) niż ta wersja programu (v{1}). Zaktualizuj program.")]
    NewerSchema(u32, u32),
}

pub type Result<T> = std::result::Result<T, DbError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct MediaStats {
    pub certificates: usize,
    pub photos: usize,
    pub documents: usize,
}

pub struct Db {
    pub(crate) conn: Connection,
}

pub(crate) fn now() -> String {
    Utc::now().to_rfc3339()
}

fn sha_hex(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Drzewo z wiersza bazy; pusty `folder_name` (stare dane) zastępuje folder wyliczony z nazwy.
pub(crate) fn tree_row(id: String, name: String, folder: String) -> Tree {
    let folder = if folder.trim().is_empty() { Tree::default_folder(&name) } else { folder };
    Tree { id: uuid_of(id), name, folder }
}

pub(crate) fn uuid_of(s: String) -> Uuid {
    Uuid::parse_str(&s).unwrap_or_default()
}

/// Porównanie wersji „a.b.c” liczbowo (puste = najstarsza).
pub fn cmp_version(a: &str, b: &str) -> std::cmp::Ordering {
    let p = |s: &str| -> Vec<u64> { s.trim().split('.').filter(|x| !x.is_empty()).map(|x| x.parse().unwrap_or(0)).collect() };
    let (x, y) = (p(a), p(b));
    (0..x.len().max(y.len()))
        .map(|i| x.get(i).unwrap_or(&0).cmp(y.get(i).unwrap_or(&0)))
        .find(|o| o.is_ne())
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// Tabele z rekordami należącymi do osoby (kolumna `person_id`), usuwane razem z nią. NOWĄ tabelę powiązaną z osobą
/// dopisz TU (i w `merge_person::PERSON_TABLES`) — inaczej po usunięciu osoby zostaną „żywe” rekordy wskazujące
/// nieistniejącą osobę (dokładnie ten błąd miała wersja C#, jej pkt 59).
const OWNED_BY_PERSON: [&str; 10] = [
    "residences",
    "events",
    "media_files",
    "research_leads",
    "research_questions",
    "research_log",
    "review_items",
    "person_comments",
    "photo_face_marks",
    "face_embeddings",
];

/// Usunięcie (miękkie) osoby ze wszystkim, co do niej należy — JEDYNE miejsce tej logiki (osoba z ostatniego drzewa, całe drzewo).
/// Pliki na dysku zostają. Rzeczy WSPÓLNE z innymi nie giną:
/// - źródło używane przez fakty innej (żywej) osoby przechodzi na nią (źródło z czytnika aktów bywa wspólne dla całego aktu);
/// - osoba występująca jako chrzestny/świadek w cudzym fakcie zostaje tam jako samo imię i nazwisko.
fn stage_delete_person(tx: &rusqlite::Connection, pid: &str, t: &str) -> Result<()> {
    tx.execute("UPDATE persons SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1 AND deleted_at IS NULL", params![pid, t])?;
    // uczestnicy WŁASNYCH faktów i małżeństw osoby znikają razem z nimi
    tx.execute(
        "UPDATE event_participants SET deleted_at = ?2, modified_at = ?2 WHERE deleted_at IS NULL AND (
            event_id IN (SELECT id FROM events WHERE person_id = ?1 AND deleted_at IS NULL)
            OR relationship_id IN (SELECT id FROM relationships WHERE (person1_id = ?1 OR person2_id = ?1) AND deleted_at IS NULL))",
        params![pid, t],
    )?;
    for table in OWNED_BY_PERSON {
        tx.execute(
            &format!("UPDATE {table} SET deleted_at = ?2, modified_at = ?2 WHERE person_id = ?1 AND deleted_at IS NULL"),
            params![pid, t],
        )?;
    }
    tx.execute(
        "UPDATE relationships SET deleted_at = ?2, modified_at = ?2 WHERE (person1_id = ?1 OR person2_id = ?1) AND deleted_at IS NULL",
        params![pid, t],
    )?;
    // osoba jako uczestnik CUDZEGO faktu: zostaje imię i nazwisko, znika tylko powiązanie z rekordem
    tx.execute(
        "UPDATE event_participants SET name = CASE WHEN TRIM(name) <> '' THEN name ELSE
                (SELECT TRIM(first_name || ' ' || last_name) FROM persons WHERE id = ?1) END,
                person_id = NULL, modified_at = ?2
          WHERE person_id = ?1 AND deleted_at IS NULL",
        params![pid, t],
    )?;
    // źródła osoby: używane jeszcze przez kogoś → przechodzą na tę osobę, nieużywane → usuwane
    let sources: Vec<String> = {
        let mut st = tx.prepare("SELECT id FROM sources WHERE person_id = ?1 AND deleted_at IS NULL")?;
        let v = st.query_map([pid], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
        v
    };
    for sid in sources {
        let heir: Option<String> = tx
            .query_row(
                "SELECT owner FROM (
                    SELECT person_id AS owner FROM events WHERE source_id = ?1 AND deleted_at IS NULL
                    UNION ALL SELECT person_id FROM residences WHERE source_id = ?1 AND deleted_at IS NULL
                    UNION ALL SELECT person1_id FROM relationships WHERE source_id = ?1 AND deleted_at IS NULL
                    UNION ALL SELECT person_id FROM research_log WHERE source_id = ?1 AND deleted_at IS NULL
                 ) WHERE owner IS NOT NULL AND owner <> ?2 LIMIT 1",
                params![sid, pid],
                |r| r.get(0),
            )
            .optional()?;
        match heir {
            Some(h) => tx.execute("UPDATE sources SET person_id = ?2, modified_at = ?3 WHERE id = ?1", params![sid, h, t])?,
            None => tx.execute("UPDATE sources SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", params![sid, t])?,
        };
    }
    Ok(())
}

impl Db {
    /// Otwiera (lub tworzy) bazę i uruchamia migracje.
    pub fn open(path: &Path) -> Result<Db> {
        Db::init(Connection::open(path)?, false)
    }

    /// Jak `open`, ale `allow_newer` pozwala otworzyć bazę o NOWSZYM schemacie (po powrocie do poprzedniej wersji programu).
    /// To bezpieczne, bo migracje są WYŁĄCZNIE dokładające (nowe tabele, nowe kolumny z wartością domyślną) — starsza wersja
    /// po prostu nie widzi nowych rzeczy. Migracji wtedy nie uruchamiamy.
    pub fn open_with(path: &Path, allow_newer: bool) -> Result<Db> {
        Db::init(Connection::open(path)?, allow_newer)
    }

    pub fn open_in_memory() -> Result<Db> {
        Db::init(Connection::open_in_memory()?, false)
    }

    fn init(mut conn: Connection, allow_newer: bool) -> Result<Db> {
        conn.pragma_update(None, "foreign_keys", true)?;
        // Genea i Genea Foto mogą pracować na tym samym pliku jednocześnie: zamiast natychmiastowego „database is locked” czekamy do 8 s
        conn.busy_timeout(std::time::Duration::from_secs(8))?;
        let found = migrate::current_version(&conn)?;
        if found > migrate::SCHEMA_VERSION {
            if !allow_newer {
                return Err(DbError::NewerSchema(found, migrate::SCHEMA_VERSION));
            }
        } else {
            migrate::run(&mut conn)?;
        }
        conn.execute("INSERT OR IGNORE INTO meta (key, value) VALUES ('db_id', ?1)", [Uuid::now_v7().to_string()])?;
        Ok(Db { conn })
    }

    /// Stały identyfikator tej bazy (nadawany przy tworzeniu, przenosi się z paczką `.genpak`).
    pub fn db_id(&self) -> Result<Uuid> {
        let v: String = self.conn.query_row("SELECT value FROM meta WHERE key = 'db_id'", [], |r| r.get(0))?;
        Ok(uuid_of(v))
    }

    /// Spójna kopia całej bazy do nowego pliku (`VACUUM INTO`), bezpieczna przy otwartej bazie.
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        if dest.exists() {
            return Err(DbError::Invalid("Plik docelowy kopii już istnieje.".into()));
        }
        self.conn.execute("VACUUM INTO ?1", [dest.to_string_lossy().as_ref()])?;
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    /// Najnowsza wersja programu, która otwierała tę bazę (jak `MaxAppVersion` w wersji C#). Baza bywa wspólna dla kilku
    /// komputerów i dla Genei z Geneą Foto, więc starsza wersja musi wiedzieć, że ktoś pracował już nowszą.
    /// Zwraca Some(zapisana), gdy zapisana jest NOWSZA niż `own` — wtedy NIC nie zmienia (decyduje użytkownik).
    /// Po powrocie do poprzedniej wersji (`lowered`) zapis jest obniżany bez pytania.
    pub fn record_app_version(&self, own: &str, lowered: bool) -> Result<Option<String>> {
        let stored = self.get_meta("max_app_version")?.unwrap_or_default();
        let cmp = cmp_version(&stored, own);
        if cmp == std::cmp::Ordering::Greater && !lowered {
            return Ok(Some(stored));
        }
        if cmp != std::cmp::Ordering::Equal {
            self.set_meta("max_app_version", own)?;
        }
        Ok(None)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Ścieżki folderów osób we wszystkich drzewach (względne, z `/`); puste pomijane.
    pub fn list_person_folders(&self) -> Result<Vec<String>> {
        let mut st =
            self.conn.prepare("SELECT DISTINCT folder_path FROM tree_persons WHERE deleted_at IS NULL AND folder_path <> '' ORDER BY 1")?;
        let rows = st.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---------- miejsca zamieszkania ----------

    pub fn list_residences(&self, person_id: Uuid) -> Result<Vec<Residence>> {
        let mut st = self.conn.prepare(
            "SELECT id, person_id, street, house_number, flat_number, city, region, country, latitude, longitude,
                    date_from, date_to, reason, year_from, year_to, reason_details, notes, source_id
               FROM residences WHERE person_id = ?1 AND deleted_at IS NULL ORDER BY created_at, id",
        )?;
        let rows = st.query_map([person_id.to_string()], |r| {
            Ok(Residence {
                id: uuid_of(r.get(0)?),
                person_id: uuid_of(r.get(1)?),
                street: r.get(2)?,
                house_number: r.get(3)?,
                flat_number: r.get(4)?,
                city: r.get(5)?,
                region: r.get(6)?,
                country: r.get(7)?,
                latitude: r.get(8)?,
                longitude: r.get(9)?,
                date_from: r.get(10)?,
                date_to: r.get(11)?,
                reason: r.get(12)?,
                year_from: r.get(13)?,
                year_to: r.get(14)?,
                reason_details: r.get(15)?,
                notes: r.get(16)?,
                source_id: r.get::<_, Option<String>>(17)?.filter(|s| !s.is_empty()).and_then(|s| Uuid::parse_str(&s).ok()),
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Dodaje albo aktualizuje miejsce zamieszkania (po `id`).
    pub fn save_residence(&self, r: &Residence) -> Result<()> {
        let t = now();
        let coords = format!("{:?}|{:?}", r.latitude, r.longitude);
        let hash = sha_hex(&[
            &r.street,
            &r.house_number,
            &r.flat_number,
            &r.city,
            &r.region,
            &r.country,
            &coords,
            &r.date_from,
            &r.date_to,
            &r.reason,
        ]);
        let source = r.source_id.map(|u| u.to_string());
        let changed = self.conn.execute(
            "UPDATE residences SET street=?2, house_number=?3, flat_number=?4, city=?5, region=?6, country=?7,
                latitude=?8, longitude=?9, date_from=?10, date_to=?11, reason=?12, modified_at=?13, hash=?14,
                year_from=?15, year_to=?16, reason_details=?17, notes=?18, source_id=?19
              WHERE id=?1 AND deleted_at IS NULL",
            params![
                r.id.to_string(),
                r.street,
                r.house_number,
                r.flat_number,
                r.city,
                r.region,
                r.country,
                r.latitude,
                r.longitude,
                r.date_from,
                r.date_to,
                r.reason,
                t,
                hash,
                r.year_from,
                r.year_to,
                r.reason_details,
                r.notes,
                source
            ],
        )?;
        if changed == 0 {
            self.conn.execute(
                "INSERT INTO residences (id, person_id, street, house_number, flat_number, city, region, country,
                    latitude, longitude, date_from, date_to, reason, created_at, modified_at, hash,
                    year_from, year_to, reason_details, notes, source_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?14,?15,?16,?17,?18,?19,?20)",
                params![
                    r.id.to_string(),
                    r.person_id.to_string(),
                    r.street,
                    r.house_number,
                    r.flat_number,
                    r.city,
                    r.region,
                    r.country,
                    r.latitude,
                    r.longitude,
                    r.date_from,
                    r.date_to,
                    r.reason,
                    t,
                    hash,
                    r.year_from,
                    r.year_to,
                    r.reason_details,
                    r.notes,
                    source
                ],
            )?;
        }
        Ok(())
    }

    pub fn delete_residence(&self, id: Uuid) -> Result<()> {
        let t = now();
        self.conn.execute("UPDATE residences SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", params![id.to_string(), t])?;
        Ok(())
    }

    /// Po zmianie nazwy folderu osoby: aktualizuje ścieżki jej plików (prefiks `old` -> `new`).
    pub fn rename_media_prefix(&self, person_id: Uuid, old: &str, new: &str) -> Result<usize> {
        let old_prefix = format!("{old}/");
        let mut n = 0;
        for m in self.list_person_media(person_id)? {
            if let Some(rest) = m.file_path.strip_prefix(&old_prefix) {
                let path = format!("{new}/{rest}");
                let hash = sha_hex(&[&path, &m.kind, &m.description, &m.date, &m.certificate_type, &m.sha256]);
                self.conn.execute(
                    "UPDATE media_files SET file_path = ?2, modified_at = ?3, hash = ?4 WHERE id = ?1",
                    params![m.id.to_string(), path, now(), hash],
                )?;
                n += 1;
            }
        }
        Ok(n)
    }

    // ---------- pliki ----------

    pub fn list_person_media(&self, person_id: Uuid) -> Result<Vec<MediaFile>> {
        Ok(self.list_media_files()?.into_iter().filter(|m| m.person_id == person_id).collect())
    }

    pub fn get_media(&self, id: Uuid) -> Result<Option<MediaFile>> {
        Ok(self.list_media_files()?.into_iter().find(|m| m.id == id))
    }

    /// Zmienia opis, datę, rodzaj i typ aktu pliku (sam plik na dysku zostaje).
    pub fn update_media_meta(&self, id: Uuid, kind: &str, description: &str, date: &str, certificate_type: &str) -> Result<()> {
        let Some(m) = self.get_media(id)? else {
            return Err(DbError::Invalid("Nie ma takiego pliku.".into()));
        };
        let hash = sha_hex(&[&m.file_path, kind, description, date, certificate_type, &m.sha256]);
        self.conn.execute(
            "UPDATE media_files SET kind=?2, description=?3, date=?4, certificate_type=?5, modified_at=?6, hash=?7
              WHERE id=?1 AND deleted_at IS NULL",
            params![id.to_string(), kind, description, date, certificate_type, now(), hash],
        )?;
        Ok(())
    }

    /// Po nadpisaniu pliku na dysku: nowa treść (suma i rozmiar) oraz opis.
    pub fn update_media_content(&self, id: Uuid, sha256: &str, size: u64, description: &str) -> Result<()> {
        let Some(m) = self.get_media(id)? else {
            return Err(DbError::Invalid("Nie ma takiego pliku.".into()));
        };
        let hash = sha_hex(&[&m.file_path, &m.kind, description, &m.date, &m.certificate_type, sha256]);
        self.conn.execute(
            "UPDATE media_files SET sha256=?2, size=?3, description=?4, modified_at=?5, hash=?6 WHERE id=?1 AND deleted_at IS NULL",
            params![id.to_string(), sha256, size as i64, description, now(), hash],
        )?;
        Ok(())
    }

    /// Usuwa wpis o pliku z bazy (miękko). Plik na dysku NIE jest kasowany.
    pub fn delete_media(&self, id: Uuid) -> Result<()> {
        let t = now();
        self.conn.execute("UPDATE media_files SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", params![id.to_string(), t])?;
        Ok(())
    }

    /// Rejestruje plik osoby (ścieżka względna do katalogu danych, z `/`).
    pub fn add_media_file(&self, m: &MediaFile) -> Result<()> {
        let t = now();
        self.conn.execute(
            "INSERT INTO media_files (id, person_id, file_path, kind, description, date, certificate_type,
                sha256, size, created_at, modified_at, hash)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?10,?11)",
            params![
                m.id.to_string(),
                m.person_id.to_string(),
                m.file_path,
                m.kind,
                m.description,
                m.date,
                m.certificate_type,
                m.sha256,
                m.size as i64,
                t,
                sha_hex(&[&m.file_path, &m.kind, &m.description, &m.date, &m.certificate_type, &m.sha256])
            ],
        )?;
        Ok(())
    }

    /// Wszystkie aktywne pliki w bazie (do eksportu paczki).
    pub fn list_media_files(&self) -> Result<Vec<MediaFile>> {
        let mut st = self.conn.prepare(
            "SELECT id, person_id, file_path, kind, description, date, certificate_type, sha256, size
               FROM media_files WHERE deleted_at IS NULL ORDER BY file_path",
        )?;
        let rows = st.query_map([], |r| {
            Ok(MediaFile {
                id: uuid_of(r.get(0)?),
                person_id: uuid_of(r.get(1)?),
                file_path: r.get(2)?,
                kind: r.get(3)?,
                description: r.get(4)?,
                date: r.get(5)?,
                certificate_type: r.get(6)?,
                sha256: r.get(7)?,
                size: r.get::<_, i64>(8)? as u64,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Liczby RÓŻNYCH plików (po nazwie, bez wielkości liter) osób z drzewa: akty, zdjęcia, dokumenty.
    /// Ten sam plik skopiowany kilku osobom ("dotyczy też innych osób") ma osobne rekordy, a liczy się raz.
    pub fn media_stats(&self, tree_id: Uuid) -> Result<MediaStats> {
        let mut st = self.conn.prepare(
            "SELECT m.file_path, m.kind, m.certificate_type FROM media_files m
               JOIN tree_persons tp ON tp.person_id = m.person_id AND tp.tree_id = ?1 AND tp.deleted_at IS NULL
              WHERE m.deleted_at IS NULL",
        )?;
        let rows = st.query_map([tree_id.to_string()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
        let (mut certs, mut photos, mut docs) =
            (std::collections::HashSet::new(), std::collections::HashSet::new(), std::collections::HashSet::new());
        for row in rows {
            let (path, kind, cert) = row?;
            let name = path.rsplit('/').next().unwrap_or(&path).to_lowercase();
            if cert != "None" {
                certs.insert(name.clone());
            }
            match kind.as_str() {
                "Photo" => photos.insert(name),
                "Document" => docs.insert(name),
                _ => false,
            };
        }
        Ok(MediaStats { certificates: certs.len(), photos: photos.len(), documents: docs.len() })
    }

    /// PRAGMA integrity_check: pusta lista = baza jest w porządku, inaczej opisy znalezionych problemów.
    pub fn integrity_problems(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("PRAGMA integrity_check")?;
        let rows: Vec<String> = st.query_map([], |r| r.get::<_, String>(0))?.collect::<std::result::Result<_, _>>()?;
        Ok(rows.into_iter().filter(|r| r != "ok").collect())
    }

    pub fn schema_version(&self) -> Result<u32> {
        Ok(self.conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    // ---------- drzewa ----------

    pub fn create_tree(&self, name: &str) -> Result<Tree> {
        self.create_tree_in(name, None)
    }

    /// Nowe drzewo z WYBRANYM folderem (jeden człon, wewnątrz katalogu danych — ścieżki w bazie zostają względne).
    /// Folder może już istnieć, np. skopiowany z wersji 1: foldery osób o zgodnych nazwach zostaną wtedy użyte ponownie.
    /// Folder używany przez inne drzewo i foldery techniczne (`kopie`, `cache`) są odrzucane.
    pub fn create_tree_in(&self, name: &str, folder: Option<&str>) -> Result<Tree> {
        let name = name.trim();
        let folder = match folder.map(str::trim).filter(|f| !f.is_empty()) {
            None => Tree::default_folder(name),
            Some(f) => {
                let s = genea_core::folders::sanitize(f);
                if s.is_empty() || s != f || f.starts_with('.') || f.starts_with('_') {
                    return Err(DbError::Invalid(format!(
                        "Nieprawidłowa nazwa folderu drzewa: „{f}” (bez ukośników i znaków specjalnych)."
                    )));
                }
                s
            }
        };
        if ["kopie", "cache", "pobrane"].contains(&folder.to_lowercase().as_str()) {
            return Err(DbError::Invalid(format!("Folderu „{folder}” nie można użyć dla drzewa (to folder techniczny).")));
        }
        if let Some(t) = self.list_trees()?.into_iter().find(|t| t.folder.to_lowercase() == folder.to_lowercase()) {
            return Err(DbError::Invalid(format!("Folder „{folder}” należy już do drzewa „{}”.", t.name)));
        }
        if name.is_empty() {
            return Err(DbError::Invalid("Nazwa drzewa nie może być pusta.".into()));
        }
        let exists: bool =
            self.conn.query_row("SELECT EXISTS(SELECT 1 FROM trees WHERE name = ?1 AND deleted_at IS NULL)", [name], |r| r.get(0))?;
        if exists {
            return Err(DbError::Invalid(format!("Drzewo „{name}” już istnieje.")));
        }
        let id = Uuid::now_v7();
        let t = now();
        self.conn.execute(
            "INSERT INTO trees (id, name, folder_name, created_at, modified_at, hash) VALUES (?1, ?2, ?5, ?3, ?3, ?4)",
            params![id.to_string(), name, t, sha_hex(&[name]), folder],
        )?;
        Ok(Tree { id, name: name.to_string(), folder })
    }

    pub fn list_trees(&self) -> Result<Vec<Tree>> {
        let mut st = self.conn.prepare("SELECT id, name, folder_name FROM trees WHERE deleted_at IS NULL ORDER BY name")?;
        let rows = st.query_map([], |r| Ok(tree_row(r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Usuwa drzewo. Osoby tylko z tego drzewa są usuwane (miękko, razem z ich
    /// relacjami); osoby współdzielone z innymi drzewami są tylko odpinane.
    /// Zwraca (usunięte, odpięte).
    pub fn delete_tree(&mut self, tree_id: Uuid) -> Result<(usize, usize)> {
        let t = now();
        let tx = self.conn.transaction()?;
        let id = tree_id.to_string();
        let mut stmt = tx.prepare(
            "SELECT person_id,
                    (SELECT COUNT(*) FROM tree_persons o
                      WHERE o.person_id = tp.person_id AND o.tree_id <> tp.tree_id AND o.deleted_at IS NULL)
               FROM tree_persons tp WHERE tp.tree_id = ?1 AND tp.deleted_at IS NULL",
        )?;
        let members: Vec<(String, i64)> = stmt.query_map([&id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?;
        drop(stmt);
        let (mut removed, mut detached) = (0, 0);
        for (pid, other_trees) in members {
            if other_trees == 0 {
                stage_delete_person(&tx, &pid, &t)?;
                removed += 1;
            } else {
                detached += 1;
            }
        }
        tx.execute("UPDATE tree_persons SET deleted_at = ?2, modified_at = ?2 WHERE tree_id = ?1 AND deleted_at IS NULL", params![id, t])?;
        tx.execute("UPDATE trees SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", params![id, t])?;
        tx.commit()?;
        Ok((removed, detached))
    }

    /// Wykonuje `f` w jednej transakcji: błąd cofa wszystko, co `f` zapisało do bazy.
    pub fn with_transaction<T>(&self, f: impl FnOnce(&Db) -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        match f(self) {
            Ok(v) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Zapamiętuje identyfikator osoby z pliku GEDCOM w obrębie drzewa.
    pub fn set_gedcom_id(&self, tree_id: Uuid, person_id: Uuid, gedcom_id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE tree_persons SET gedcom_id = ?3 WHERE tree_id = ?1 AND person_id = ?2 AND deleted_at IS NULL",
            params![tree_id.to_string(), person_id.to_string(), gedcom_id],
        )?;
        Ok(())
    }

    /// Osoba z danego drzewa zaimportowana wcześniej pod tym identyfikatorem GEDCOM.
    pub fn find_person_by_gedcom(&self, tree_id: Uuid, gedcom_id: &str) -> Result<Option<Uuid>> {
        let id: Option<String> = self
            .conn
            .query_row(
                "SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND gedcom_id = ?2 AND gedcom_id <> '' AND deleted_at IS NULL",
                params![tree_id.to_string(), gedcom_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(id.map(uuid_of))
    }

    // ---------- osoby ----------

    pub fn insert_person(&self, p: &Person) -> Result<()> {
        let t = now();
        self.conn.execute(
            "INSERT INTO persons (id, first_name, last_name, maiden_name, gender, birth_date, birth_year,
                birth_place, birth_country, birth_voivodeship, death_date, death_place, death_country,
                death_voivodeship, death_cemetery, notes, created_at, modified_at, hash,
                birth_street, birth_house_number, birth_flat_number, death_street, death_house_number, death_flat_number)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?17,?18,?19,?20,?21,?22,?23,?24)",
            params![
                p.id.to_string(),
                p.first_name,
                p.last_name,
                p.maiden_name,
                p.gender.as_str(),
                p.birth_date,
                p.birth_year,
                p.birth_place,
                p.birth_country,
                p.birth_voivodeship,
                p.death_date,
                p.death_place,
                p.death_country,
                p.death_voivodeship,
                p.death_cemetery,
                p.notes,
                t,
                p.content_hash(),
                p.birth_street,
                p.birth_house_number,
                p.birth_flat_number,
                p.death_street,
                p.death_house_number,
                p.death_flat_number
            ],
        )?;
        Ok(())
    }

    pub fn update_person(&self, p: &Person) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE persons SET first_name=?2, last_name=?3, maiden_name=?4, gender=?5, birth_date=?6,
                birth_year=?7, birth_place=?8, birth_country=?9, birth_voivodeship=?10, death_date=?11,
                death_place=?12, death_country=?13, death_voivodeship=?14, death_cemetery=?15, notes=?16,
                modified_at=?17, hash=?18,
                birth_street=?19, birth_house_number=?20, birth_flat_number=?21,
                death_street=?22, death_house_number=?23, death_flat_number=?24
              WHERE id=?1 AND deleted_at IS NULL",
            params![
                p.id.to_string(),
                p.first_name,
                p.last_name,
                p.maiden_name,
                p.gender.as_str(),
                p.birth_date,
                p.birth_year,
                p.birth_place,
                p.birth_country,
                p.birth_voivodeship,
                p.death_date,
                p.death_place,
                p.death_country,
                p.death_voivodeship,
                p.death_cemetery,
                p.notes,
                now(),
                p.content_hash(),
                p.birth_street,
                p.birth_house_number,
                p.birth_flat_number,
                p.death_street,
                p.death_house_number,
                p.death_flat_number
            ],
        )?;
        if n == 0 {
            return Err(DbError::Invalid("Nie ma takiej osoby.".into()));
        }
        Ok(())
    }

    pub fn get_person(&self, id: Uuid) -> Result<Option<Person>> {
        Ok(self
            .conn
            .query_row(&format!("{PERSON_SELECT} WHERE id = ?1 AND deleted_at IS NULL"), [id.to_string()], person_row)
            .optional()?)
    }

    /// Osoby drzewa posortowane po nazwisku i imieniu.
    pub fn list_persons(&self, tree_id: Uuid) -> Result<Vec<Person>> {
        let sql = format!(
            "{PERSON_SELECT} WHERE deleted_at IS NULL AND id IN
               (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)
             ORDER BY last_name COLLATE NOCASE, first_name COLLATE NOCASE"
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map([tree_id.to_string()], person_row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Dodaje osobę do drzewa (z folderem względnym). Powtórne dodanie jest bezpieczne.
    pub fn add_person_to_tree(&self, tree_id: Uuid, person_id: Uuid, folder_path: &str) -> Result<()> {
        let t = now();
        self.conn.execute(
            "INSERT OR IGNORE INTO tree_persons (id, tree_id, person_id, folder_path, created_at, modified_at, hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
            params![Uuid::now_v7().to_string(), tree_id.to_string(), person_id.to_string(), folder_path, t, sha_hex(&[folder_path])],
        )?;
        Ok(())
    }

    /// Drzewa, do których należy osoba, wraz z ich folderami.
    pub fn person_trees(&self, person_id: Uuid) -> Result<Vec<(Tree, String)>> {
        let mut st = self.conn.prepare(
            "SELECT t.id, t.name, tp.folder_path, t.folder_name FROM tree_persons tp JOIN trees t ON t.id = tp.tree_id
              WHERE tp.person_id = ?1 AND tp.deleted_at IS NULL AND t.deleted_at IS NULL ORDER BY t.name",
        )?;
        let rows = st.query_map([person_id.to_string()], |r| Ok((tree_row(r.get(0)?, r.get(1)?, r.get(3)?), r.get::<_, String>(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Zapisuje nową (względną) ścieżkę folderu osoby w danym drzewie.
    pub fn set_folder_path(&self, tree_id: Uuid, person_id: Uuid, folder_path: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE tree_persons SET folder_path = ?3, modified_at = ?4, hash = ?5
              WHERE tree_id = ?1 AND person_id = ?2 AND deleted_at IS NULL",
            params![tree_id.to_string(), person_id.to_string(), folder_path, now(), sha_hex(&[folder_path])],
        )?;
        Ok(())
    }

    /// Usuwa osobę z drzewa. Jeśli nie należy do żadnego innego drzewa, jest usuwana
    /// całkowicie (miękko, z relacjami i danymi), w przeciwnym razie tylko odpinana.
    /// Zwraca `true`, gdy osoba została usunięta.
    pub fn remove_person_from_tree(&mut self, tree_id: Uuid, person_id: Uuid) -> Result<bool> {
        let t = now();
        let (tid, pid) = (tree_id.to_string(), person_id.to_string());
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE tree_persons SET deleted_at = ?3, modified_at = ?3
              WHERE tree_id = ?1 AND person_id = ?2 AND deleted_at IS NULL",
            params![tid, pid, t],
        )?;
        let still_used: bool =
            tx.query_row("SELECT EXISTS(SELECT 1 FROM tree_persons WHERE person_id = ?1 AND deleted_at IS NULL)", [&pid], |r| r.get(0))?;
        if !still_used {
            stage_delete_person(&tx, &pid, &t)?;
        }
        tx.commit()?;
        Ok(!still_used)
    }

    // ---------- relacje ----------

    /// Tworzy relację; duplikat (ten sam rodzaj i ta sama para; dla małżeństwa
    /// niezależnie od kolejności) jest pomijany i zwracany jest istniejący identyfikator.
    pub fn add_relationship(&self, person1: Uuid, person2: Uuid, kind: RelationKind) -> Result<Uuid> {
        Ok(self.add_relationship_ext(person1, person2, kind, "", "")?.0)
    }

    /// Jak `add_relationship`, ale z datą i miejscem (np. ślubu). Zwraca `(id, czy_utworzona)`.
    /// Dla istniejącej relacji uzupełnia datę/miejsce tylko wtedy, gdy były puste.
    pub fn add_relationship_ext(&self, person1: Uuid, person2: Uuid, kind: RelationKind, date: &str, place: &str) -> Result<(Uuid, bool)> {
        if person1 == person2 {
            return Err(DbError::Invalid("Osoba nie może być powiązana sama ze sobą.".into()));
        }
        let (a, b) = (person1.to_string(), person2.to_string());
        let existing: Option<(String, String, String, String)> = self
            .conn
            .query_row(
                "SELECT id, date, place, notes FROM relationships WHERE kind = ?3 AND deleted_at IS NULL AND
                   ((person1_id = ?1 AND person2_id = ?2) OR (?3 = 'Spouse' AND person1_id = ?2 AND person2_id = ?1))",
                params![a, b, kind.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        if let Some((id, old_date, old_place, notes)) = existing {
            let id = uuid_of(id);
            if (old_date.is_empty() && !date.is_empty()) || (old_place.is_empty() && !place.is_empty()) {
                let d = if old_date.is_empty() { date } else { &old_date };
                let pl = if old_place.is_empty() { place } else { &old_place };
                self.update_relationship(id, d, pl, &notes)?;
            }
            return Ok((id, false));
        }
        let id = Uuid::now_v7();
        let t = now();
        self.conn.execute(
            "INSERT INTO relationships (id, person1_id, person2_id, kind, date, place, created_at, modified_at, hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)",
            params![id.to_string(), a, b, kind.as_str(), date, place, t, sha_hex(&[&a, &b, kind.as_str(), date, place, ""])],
        )?;
        Ok((id, true))
    }

    pub fn remove_relationship(&self, id: Uuid) -> Result<()> {
        let t = now();
        self.conn.execute("UPDATE relationships SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", params![id.to_string(), t])?;
        Ok(())
    }

    /// Zmienia datę, miejsce i uwagi relacji (np. ślubu).
    pub fn update_relationship(&self, id: Uuid, date: &str, place: &str, notes: &str) -> Result<()> {
        let (a, b, kind): (String, String, String) = self
            .conn
            .query_row(
                "SELECT person1_id, person2_id, kind FROM relationships WHERE id = ?1 AND deleted_at IS NULL",
                [id.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| DbError::Invalid("Nie ma takiego powiązania.".into()))?;
        self.conn.execute(
            "UPDATE relationships SET date=?2, place=?3, notes=?4, modified_at=?5, hash=?6 WHERE id=?1",
            params![id.to_string(), date, place, notes, now(), sha_hex(&[&a, &b, &kind, date, place, notes])],
        )?;
        Ok(())
    }

    /// Czy `ancestor` jest przodkiem (rodzicem, dziadkiem…) osoby `person`.
    pub fn is_ancestor(&self, ancestor: Uuid, person: Uuid) -> Result<bool> {
        Ok(self.conn.query_row(
            "WITH RECURSIVE anc(id) AS (
                SELECT person1_id FROM relationships WHERE person2_id = ?2 AND kind = 'ParentChild' AND deleted_at IS NULL
                UNION
                SELECT r.person1_id FROM relationships r JOIN anc ON r.person2_id = anc.id
                 WHERE r.kind = 'ParentChild' AND r.deleted_at IS NULL)
             SELECT EXISTS(SELECT 1 FROM anc WHERE id = ?1)",
            params![ancestor.to_string(), person.to_string()],
            |r| r.get(0),
        )?)
    }

    fn parent_ids(&self, child: Uuid) -> Result<Vec<Uuid>> {
        let mut st = self.conn.prepare(
            "SELECT r.person1_id FROM relationships r JOIN persons p ON p.id = r.person1_id AND p.deleted_at IS NULL
              WHERE r.person2_id = ?1 AND r.kind = 'ParentChild' AND r.deleted_at IS NULL",
        )?;
        let rows = st.query_map([child.to_string()], |r| Ok(uuid_of(r.get(0)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Rodzice, małżonkowie i dzieci osoby (w tej kolejności). Dzieci po roku urodzenia.
    pub fn family_of(&self, person_id: Uuid) -> Result<Vec<FamilyMember>> {
        let mut out: Vec<FamilyMember> = Vec::new();
        for (id, kind, p1, p2, date, place, notes) in self.relationship_rows(person_id)? {
            let (other_id, role) = match kind {
                RelationKind::ParentChild if p2 == person_id => (p1, "parent"),
                RelationKind::ParentChild => (p2, "child"),
                RelationKind::Spouse => (if p1 == person_id { p2 } else { p1 }, "spouse"),
                _ => continue,
            };
            if let Some(person) = self.get_person(other_id)? {
                out.push(FamilyMember { relationship_id: id, role: role.into(), person, date, place, notes });
            }
        }
        let rank = |m: &FamilyMember| match m.role.as_str() {
            "parent" => 0,
            "spouse" => 1,
            _ => 2,
        };
        let year = |m: &FamilyMember| m.person.birth_year.unwrap_or(i32::MAX);
        out.sort_by(|a, b| {
            rank(a).cmp(&rank(b)).then_with(|| {
                if a.role == "parent" {
                    // ojciec przed matką
                    (a.person.gender != Gender::Male).cmp(&(b.person.gender != Gender::Male))
                } else {
                    year(a).cmp(&year(b))
                }
            })
        });
        Ok(out)
    }

    #[allow(clippy::type_complexity)]
    fn relationship_rows(&self, person_id: Uuid) -> Result<Vec<(Uuid, RelationKind, Uuid, Uuid, String, String, String)>> {
        let mut st = self.conn.prepare(
            "SELECT id, kind, person1_id, person2_id, date, place, notes FROM relationships
              WHERE (person1_id = ?1 OR person2_id = ?1) AND deleted_at IS NULL ORDER BY created_at, id",
        )?;
        let rows = st.query_map([person_id.to_string()], |r| {
            Ok((
                uuid_of(r.get(0)?),
                RelationKind::parse(&r.get::<_, String>(1)?),
                uuid_of(r.get(2)?),
                uuid_of(r.get(3)?),
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Łączy dwie istniejące osoby jako krewnych. `relation` mówi, kim jest `relative` względem
    /// `person`. Dla dziecka można podać drugiego rodzica. Wszystko jest sprawdzane PRZED zapisem:
    /// bez pętli w rodzie (nikt nie jest własnym przodkiem) i z najwyżej dwojgiem rodziców.
    pub fn link_relative(&self, person: Uuid, relative: Uuid, relation: Relation, other_parent: Option<Uuid>) -> Result<usize> {
        let mut created = 0;
        if person == relative {
            return Err(DbError::Invalid("Osoba nie może być własnym krewnym.".into()));
        }
        for id in [person, relative].into_iter().chain(other_parent) {
            if self.get_person(id)?.is_none() {
                return Err(DbError::Invalid("Nie ma takiej osoby.".into()));
            }
        }
        match relation {
            Relation::Father | Relation::Mother => {
                self.check_parent(relative, person)?;
                created += self.add_relationship_ext(relative, person, RelationKind::ParentChild, "", "")?.1 as usize;
            }
            Relation::Son | Relation::Daughter => {
                self.check_parent(person, relative)?;
                if let Some(other) = other_parent {
                    if other == person || other == relative {
                        return Err(DbError::Invalid("Drugi rodzic musi być inną osobą.".into()));
                    }
                    self.check_parent(other, relative)?;
                    let mut after = self.parent_ids(relative)?;
                    for p in [person, other] {
                        if !after.contains(&p) {
                            after.push(p);
                        }
                    }
                    if after.len() > 2 {
                        return Err(DbError::Invalid("Dziecko może mieć najwyżej dwoje rodziców.".into()));
                    }
                    created += self.add_relationship_ext(person, relative, RelationKind::ParentChild, "", "")?.1 as usize;
                    created += self.add_relationship_ext(other, relative, RelationKind::ParentChild, "", "")?.1 as usize;
                } else {
                    created += self.add_relationship_ext(person, relative, RelationKind::ParentChild, "", "")?.1 as usize;
                }
            }
            Relation::Husband => {
                created += self.add_relationship_ext(relative, person, RelationKind::Spouse, "", "")?.1 as usize;
            }
            Relation::Wife => {
                created += self.add_relationship_ext(person, relative, RelationKind::Spouse, "", "")?.1 as usize;
            }
        }
        Ok(created)
    }

    /// Sprawdza, czy `parent` może zostać rodzicem `child`.
    fn check_parent(&self, parent: Uuid, child: Uuid) -> Result<()> {
        if self.is_ancestor(child, parent)? {
            return Err(DbError::Invalid("To utworzyłoby pętlę w rodzie: rodzicem nie może zostać potomek tej osoby.".into()));
        }
        let parents = self.parent_ids(child)?;
        if !parents.contains(&parent) && parents.len() >= 2 {
            return Err(DbError::Invalid("Ta osoba ma już dwoje rodziców.".into()));
        }
        Ok(())
    }

    /// Relacje, w których występuje osoba: (id, rodzaj, osoba1, osoba2).
    pub fn person_relationships(&self, person_id: Uuid) -> Result<Vec<(Uuid, RelationKind, Uuid, Uuid)>> {
        let mut st = self.conn.prepare(
            "SELECT id, kind, person1_id, person2_id FROM relationships
              WHERE (person1_id = ?1 OR person2_id = ?1) AND deleted_at IS NULL",
        )?;
        let rows = st.query_map([person_id.to_string()], |r| {
            Ok((uuid_of(r.get(0)?), RelationKind::parse(&r.get::<_, String>(1)?), uuid_of(r.get(2)?), uuid_of(r.get(3)?)))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}

const PERSON_SELECT: &str = "SELECT id, first_name, last_name, maiden_name, gender, birth_date, birth_year,
    birth_place, birth_country, birth_voivodeship, death_date, death_place, death_country,
    death_voivodeship, death_cemetery, notes,
    birth_street, birth_house_number, birth_flat_number, death_street, death_house_number, death_flat_number FROM persons";

fn person_row(r: &rusqlite::Row) -> rusqlite::Result<Person> {
    Ok(Person {
        id: uuid_of(r.get(0)?),
        first_name: r.get(1)?,
        last_name: r.get(2)?,
        maiden_name: r.get(3)?,
        gender: Gender::parse(&r.get::<_, String>(4)?),
        birth_date: r.get(5)?,
        birth_year: r.get(6)?,
        birth_place: r.get(7)?,
        birth_country: r.get(8)?,
        birth_voivodeship: r.get(9)?,
        death_date: r.get(10)?,
        death_place: r.get(11)?,
        death_country: r.get(12)?,
        death_voivodeship: r.get(13)?,
        death_cemetery: r.get(14)?,
        notes: r.get(15)?,
        birth_street: r.get(16)?,
        birth_house_number: r.get(17)?,
        birth_flat_number: r.get(18)?,
        death_street: r.get(19)?,
        death_house_number: r.get(20)?,
        death_flat_number: r.get(21)?,
    })
}

#[cfg(test)]
mod folder_tests {
    use super::*;

    #[test]
    fn nowe_drzewo_ma_folder_z_nazwy() {
        let db = Db::open_in_memory().unwrap();
        let t = db.create_tree("Rodzina Wróblewskich").unwrap();
        assert_eq!(t.folder, "Rodzina Wróblewskich");
        let t2 = db.create_tree("A:B/C").unwrap();
        assert_eq!(t2.folder, "A_B_C");
        assert_eq!(db.list_trees().unwrap().iter().find(|x| x.id == t.id).unwrap().folder, "Rodzina Wróblewskich");
    }

    #[test]
    fn backfill_folderu_z_istniejacych_sciezek_osob() {
        // Odtwarzamy sytuację po migracji z Windows: drzewo bez folder_name, osoby ze ścieżkami pod „Rodzina_Testowa”.
        let db = Db::open_in_memory().unwrap();
        let t = db.create_tree("Rodzina Testowa").unwrap();
        for (i, rel) in ["Rodzina_Testowa/Kowalski/Kowalski_Jan", "Rodzina_Testowa/Nowak/Nowak_Ewa", "Inny/X/Y", ""].iter().enumerate() {
            let p = genea_core::Person::new(&format!("Os{i}"), "T");
            db.insert_person(&p).unwrap();
            db.add_person_to_tree(t.id, p.id, rel).unwrap();
        }
        db.conn.execute("UPDATE trees SET folder_name = ''", []).unwrap();
        let backfill = include_str!("../migrations/0008_tree_folder.sql").split("-- BACKFILL").nth(1).unwrap().split_once('\n').unwrap().1;
        db.conn.execute_batch(backfill).unwrap();
        assert_eq!(db.list_trees().unwrap()[0].folder, "Rodzina_Testowa"); // najczęstszy pierwszy element
                                                                           // puste folder_name (stara baza bez osób) → folder z nazwy
        db.conn.execute("UPDATE trees SET folder_name = ''", []).unwrap();
        assert_eq!(db.list_trees().unwrap()[0].folder, "Rodzina Testowa");
    }
}
