// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! One-time migration of data from the earlier Windows application (C#, MSSQL) to Nosse's SQLite database.
//!
//! Input: a dump of the MSSQL tables as JSON files (`tools/migracja/zrzut_mssql.ps1`, read-only) and the tree folders
//! on disk (absolute paths stored in the data). Output: a NEW Nosse data directory (database + copied folders).
//! Nothing in the source is changed: files are COPIED (with a SHA-256 and a size check), and this program never touches
//! the MSSQL database at all. Tables that Nosse does not have yet (leads, research questions, books…)
//! stay in the JSON dump and will arrive in later stages.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use nosse_db::{Db, DbError, RawRow};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

type Row = Map<String, Value>;

pub struct Options {
    pub copy_files: bool,
    /// Do not copy folders whose name starts with `_` (work folders such as `_Badania`, not anybody's documents).
    /// A file inside such a folder that the data refers to (a source, a media file) is still copied on its own.
    pub skip_underscore_dirs: bool,
}

#[derive(Default, Debug)]
pub struct Report {
    pub lines: Vec<String>,
    pub problems: Vec<String>,
}

impl Report {
    fn info(&mut self, s: impl Into<String>) {
        let s = s.into();
        eprintln!("{s}");
        self.lines.push(s);
    }
    fn check(&mut self, ok: bool, what: impl Into<String>) {
        let what = what.into();
        let line = format!("{} {what}", if ok { "[OK]    " } else { "[BŁĄD]  " });
        eprintln!("{line}");
        self.lines.push(line);
        if !ok {
            self.problems.push(what);
        }
    }
}

// ---------- odczyt zrzutu ----------

fn load(dump: &Path, name: &str, required: bool) -> Result<Vec<Row>, String> {
    let path = dump.join(format!("{name}.json"));
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) if !required => return Ok(Vec::new()),
        Err(e) => return Err(format!("Brak pliku zrzutu {}: {e}", path.display())),
    };
    let text = text.trim_start_matches('\u{feff}');
    let v: Value = serde_json::from_str(text).map_err(|e| format!("{}: {e}", path.display()))?;
    match v {
        Value::Array(a) => Ok(a.into_iter().filter_map(|x| if let Value::Object(m) = x { Some(m) } else { None }).collect()),
        Value::Object(m) => Ok(vec![m]),
        _ => Ok(Vec::new()),
    }
}

fn txt(r: &Row, k: &str) -> String {
    match r.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn int(r: &Row, k: &str) -> Option<i64> {
    match r.get(k) {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

fn real(r: &Row, k: &str) -> Option<String> {
    let f: f64 = match r.get(k) {
        Some(Value::Number(n)) => n.as_f64()?,
        Some(Value::String(s)) => s.trim().parse().ok()?,
        _ => return None,
    };
    Some(f.to_string())
}

/// An MSSQL time (datetime2, e.g. "2026-07-16T12:34:56.1234567") as RFC 3339; on error = now.
fn ts(r: &Row, k: &str) -> String {
    let s = txt(r, k);
    let t = s.trim_end_matches('Z');
    chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S%.f")
        .map(|d| format!("{}+00:00", d.format("%Y-%m-%dT%H:%M:%S%.f")))
        .unwrap_or_else(|_| chrono::Utc::now().to_rfc3339())
}

// ---------- paths ----------

fn norm(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_string()
}

/// A path from the dump as a path on this disk. The dump comes from Windows and uses `\`, which is an ordinary
/// character in a file name elsewhere, so outside Windows it has to become `/` or no folder would ever be found.
fn disk_path(p: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(p)
    } else {
        PathBuf::from(p.replace('\\', "/"))
    }
}

struct Roots {
    /// (source directory without a trailing slash, lowercase version, folder name in Nosse)
    items: Vec<(String, String, String)>,
}

impl Roots {
    fn new(trees: &[Row]) -> Roots {
        let items = trees
            .iter()
            .filter_map(|t| {
                let root = norm(&txt(t, "RootFolderPath"));
                if root.is_empty() {
                    return None;
                }
                let name = root.rsplit('/').next().unwrap_or(&root).to_string();
                Some((root.clone(), root.to_lowercase(), name))
            })
            .collect();
        Roots { items }
    }

    /// Absolute path from the source → relative in Nosse ("<tree folder>/<rest>", `/` separators).
    fn rel(&self, abs: &str) -> Option<String> {
        let np = norm(abs);
        let low = np.to_lowercase();
        for (root, root_low, name) in &self.items {
            let inside = low == *root_low || low.starts_with(&format!("{root_low}/"));
            if inside && low.len() == np.len() && root.len() == root_low.len() {
                let rest = np[root.len()..].trim_start_matches('/');
                return Some(if rest.is_empty() { name.clone() } else { format!("{name}/{rest}") });
            }
        }
        None
    }
}

// ---------- copying files ----------

#[derive(Default)]
struct CopyStats {
    files: usize,
    dirs: usize,
    bytes: u64,
    /// key: lowercase relative path → (sha256, size)
    index: HashMap<String, (String, u64)>,
    errors: Vec<String>,
    /// folders left out because their name starts with `_`
    skipped_dirs: Vec<PathBuf>,
    /// files copied one by one from such folders because the data refers to them
    referenced: usize,
}

fn copy_hashing(src: &Path, dst: &Path) -> std::io::Result<(String, u64)> {
    let mut input = fs::File::open(src)?;
    let mut output = fs::File::create(dst)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        output.write_all(&buf[..n])?;
        total += n as u64;
    }
    output.flush()?;
    drop(output);
    let written = fs::metadata(dst)?.len();
    if written != total {
        return Err(std::io::Error::other(format!("rozmiar po zapisie {written} ≠ odczytany {total}")));
    }
    Ok((h.finalize().iter().map(|b| format!("{b:02x}")).collect(), total))
}

fn copy_tree(src: &Path, dst: &Path, rel_base: &str, skip_underscore: bool, stats: &mut CopyStats) {
    if let Err(e) = fs::create_dir_all(dst) {
        stats.errors.push(format!("{}: {e}", dst.display()));
        return;
    }
    stats.dirs += 1;
    let Ok(rd) = fs::read_dir(src) else {
        stats.errors.push(format!("Nie można odczytać katalogu {}", src.display()));
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let rel = format!("{rel_base}/{name}");
        let Ok(ty) = e.file_type() else { continue };
        if ty.is_dir() {
            if skip_underscore && name.starts_with('_') {
                stats.skipped_dirs.push(e.path());
                continue;
            }
            copy_tree(&e.path(), &dst.join(&name), &rel, skip_underscore, stats);
        } else if ty.is_file() {
            match copy_hashing(&e.path(), &dst.join(&name)) {
                Ok((sha, size)) => {
                    stats.files += 1;
                    stats.bytes += size;
                    stats.index.insert(rel.to_lowercase(), (sha, size));
                    if stats.files.is_multiple_of(200) {
                        eprintln!("  skopiowano {} plików ({:.0} MB)…", stats.files, stats.bytes as f64 / 1_048_576.0);
                    }
                }
                Err(err) => stats.errors.push(format!("{}: {err}", e.path().display())),
            }
        }
    }
}

// ---------- building records ----------

fn rec(id: Uuid, created: String, fields: Vec<(&str, Option<String>)>) -> RawRow {
    RawRow {
        id: id.to_string(),
        created_at: created.clone(),
        modified_at: created,
        deleted_at: None,
        fields: fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<BTreeMap<_, _>>(),
    }
}

fn s(v: String) -> Option<String> {
    Some(v)
}

struct Ids {
    trees: HashMap<i64, Uuid>,
    persons: HashMap<i64, Uuid>,
    sources: HashMap<i64, Uuid>,
    relationships: HashMap<i64, Uuid>,
    events: HashMap<i64, Uuid>,
    residences: HashMap<i64, Uuid>,
    participants: HashMap<i64, Uuid>,
    media: HashMap<i64, Uuid>,
    leads: HashMap<i64, Uuid>,
    questions: HashMap<i64, Uuid>,
    log: HashMap<i64, Uuid>,
    review: HashMap<i64, Uuid>,
    comments: HashMap<i64, Uuid>,
    marks: HashMap<i64, Uuid>,
    faces: HashMap<i64, Uuid>,
    books: HashMap<i64, Uuid>,
    files: HashMap<i64, Uuid>,
    bookmarks: HashMap<i64, Uuid>,
}

fn map_ids(rows: &[Row]) -> HashMap<i64, Uuid> {
    let mut sorted: Vec<i64> = rows.iter().filter_map(|r| int(r, "Id")).collect();
    sorted.sort_unstable();
    sorted.into_iter().map(|i| (i, Uuid::now_v7())).collect()
}

/// A date without the time (YYYY-MM-DD) from an MSSQL time text; empty when missing.
fn day(r: &Row, k: &str) -> String {
    let t = txt(r, k);
    if t.len() >= 10 && t.as_bytes()[4] == b'-' {
        t[..10].to_string()
    } else {
        String::new()
    }
}

fn flag(r: &Row, k: &str) -> Option<String> {
    match r.get(k) {
        Some(Value::Bool(b)) => Some(if *b { "1" } else { "0" }.to_string()),
        Some(Value::Number(n)) => Some(if n.as_i64() == Some(0) { "0" } else { "1" }.to_string()),
        _ => None,
    }
}

fn opt_id(map: &HashMap<i64, Uuid>, r: &Row, k: &str) -> Option<String> {
    int(r, k).and_then(|i| map.get(&i)).map(|u| u.to_string())
}

/// The main function: fills `data_dir` (must be empty or not exist) from the dump.
pub fn migrate(dump: &Path, data_dir: &Path, opts: &Options) -> Result<Report, String> {
    let mut rep = Report::default();
    if data_dir.join("genea.sqlite").exists() {
        return Err(format!("W {} jest już baza Nosse. Wskaż nowy, pusty katalog.", data_dir.display()));
    }
    if data_dir.exists() && fs::read_dir(data_dir).map(|mut d| d.next().is_some()).unwrap_or(false) {
        return Err(format!("Katalog {} nie jest pusty. Wskaż nowy, pusty katalog.", data_dir.display()));
    }

    let trees = load(dump, "FamilyTrees", true)?;
    let persons = load(dump, "Persons", true)?;
    let tree_persons = load(dump, "TreePersons", true)?;
    let relationships = load(dump, "Relationships", false)?;
    let residences = load(dump, "Residences", false)?;
    let events = load(dump, "Events", false)?;
    let participants = load(dump, "EventParticipants", false)?;
    let sources = load(dump, "Sources", false)?;
    let media = load(dump, "MediaFiles", false)?;
    let leads = load(dump, "ResearchLeads", false)?;
    let questions = load(dump, "ResearchQuestions", false)?;
    let research_log = load(dump, "ResearchLog", false)?;
    let review = load(dump, "ReviewItems", false)?;
    let comments = load(dump, "PersonComments", false)?;
    let marks = load(dump, "PhotoFaceMarks", false)?;
    let faces = load(dump, "FaceEmbeddings", false)?;
    let books = load(dump, "ScanBooks", false)?;
    let scan_files = load(dump, "ScanFiles", false)?;
    let bookmarks = load(dump, "ScanBookmarks", false)?;
    rep.info(format!(
        "Zrzut: drzewa {}, osoby {}, przynależności {}, relacje {}, miejsca {}, zdarzenia {}, uczestnicy {}, źródła {}, pliki {}",
        trees.len(),
        persons.len(),
        tree_persons.len(),
        relationships.len(),
        residences.len(),
        events.len(),
        participants.len(),
        sources.len(),
        media.len()
    ));

    let roots = Roots::new(&trees);
    fs::create_dir_all(data_dir).map_err(|e| format!("Nie można utworzyć {}: {e}", data_dir.display()))?;

    // 1. Copying the tree folders (the source is left untouched).
    let mut stats = CopyStats::default();
    if opts.copy_files {
        for t in &trees {
            let root = txt(t, "RootFolderPath");
            if root.is_empty() {
                continue;
            }
            let rootp = disk_path(&root);
            let name = roots.rel(&root).unwrap_or_default();
            if !rootp.is_dir() {
                rep.info(format!("Uwaga: folder drzewa „{}” nie istnieje na dysku: {root}", txt(t, "Name")));
                continue;
            }
            rep.info(format!("Kopiuję folder drzewa „{}” → {}", txt(t, "Name"), data_dir.join(&name).display()));
            copy_tree(&rootp, &data_dir.join(&name), &name, opts.skip_underscore_dirs, &mut stats);
        }
        for d in &stats.skipped_dirs {
            rep.info(format!("Pominięto katalog roboczy (nie jest kopiowany): {}", d.display()));
        }
        // Files the data refers to that lie in a skipped folder are copied one by one, so nothing in the database
        // points outside the new data directory.
        let wanted: Vec<String> = media.iter().chain(sources.iter()).map(|r| txt(r, "FilePath")).filter(|p| !p.is_empty()).collect();
        for abs in wanted {
            let Some(rel) = roots.rel(&abs) else { continue };
            let key = rel.to_lowercase();
            let src = disk_path(&abs);
            if stats.index.contains_key(&key) || !src.is_file() {
                continue;
            }
            let dst = data_dir.join(&rel);
            if let Some(parent) = dst.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    stats.errors.push(format!("{}: {e}", parent.display()));
                    continue;
                }
            }
            match copy_hashing(&src, &dst) {
                Ok((sha, size)) => {
                    stats.files += 1;
                    stats.referenced += 1;
                    stats.bytes += size;
                    stats.index.insert(key, (sha, size));
                }
                Err(err) => stats.errors.push(format!("{abs}: {err}")),
            }
        }
        if stats.referenced > 0 {
            rep.info(format!("Skopiowano osobno {} plików z katalogów roboczych, na które wskazują dane.", stats.referenced));
        }
        rep.info(format!("Skopiowano {} plików w {} katalogach ({:.1} MB).", stats.files, stats.dirs, stats.bytes as f64 / 1_048_576.0));
        let errors = stats.errors.clone();
        rep.check(errors.is_empty(), format!("kopiowanie plików bez błędów ({} błędów)", errors.len()));
        for e in errors.iter().take(20) {
            rep.info(format!("    {e}"));
        }
    }

    // 2. Identyfikatory.
    let ids = Ids {
        trees: map_ids(&trees),
        persons: map_ids(&persons),
        sources: map_ids(&sources),
        relationships: map_ids(&relationships),
        events: map_ids(&events),
        residences: map_ids(&residences),
        participants: map_ids(&participants),
        media: map_ids(&media),
        leads: map_ids(&leads),
        questions: map_ids(&questions),
        log: map_ids(&research_log),
        review: map_ids(&review),
        comments: map_ids(&comments),
        marks: map_ids(&marks),
        faces: map_ids(&faces),
        books: map_ids(&books),
        files: map_ids(&scan_files),
        bookmarks: map_ids(&bookmarks),
    };

    // 3. The database.
    let db = Db::open(&data_dir.join("genea.sqlite")).map_err(|e| e.to_string())?;
    let mut tree_of_person: HashMap<i64, Vec<(i64, Row)>> = HashMap::new();
    for tp in &tree_persons {
        if let (Some(t), Some(p)) = (int(tp, "FamilyTreeId"), int(tp, "PersonId")) {
            tree_of_person.entry(p).or_default().push((t, tp.clone()));
        }
    }
    let person_by_id: HashMap<i64, &Row> = persons.iter().filter_map(|p| int(p, "Id").map(|i| (i, p))).collect();
    let mut missing_files: Vec<String> = Vec::new();
    let mut unmapped_paths: Vec<String> = Vec::new();

    let result = db.with_transaction(|db| -> Result<(), DbError> {
        let up = |table: &str, row: RawRow| db.raw_upsert(table, &row);
        for t in &trees {
            let id = ids.trees[&int(t, "Id").unwrap_or(0)];
            let folder = roots.rel(&txt(t, "RootFolderPath")).unwrap_or_else(|| nosse_core::Tree::default_folder(&txt(t, "Name")));
            up(
                "trees",
                rec(
                    id,
                    ts(t, "CreatedAt"),
                    vec![("name", s(txt(t, "Name"))), ("description", s(txt(t, "Description"))), ("folder_name", s(folder))],
                ),
            )?;
        }
        for p in &persons {
            let id = ids.persons[&int(p, "Id").unwrap_or(0)];
            let g = match txt(p, "Gender").as_str() {
                "Male" => "Male",
                "Female" => "Female",
                _ => "Unknown",
            };
            up(
                "persons",
                rec(
                    id,
                    ts(p, "CreatedAt"),
                    vec![
                        ("first_name", s(txt(p, "FirstName"))),
                        ("last_name", s(txt(p, "LastName"))),
                        ("maiden_name", s(txt(p, "MaidenName"))),
                        ("gender", s(g.into())),
                        ("birth_date", s(txt(p, "BirthDate"))),
                        ("birth_year", int(p, "BirthYear").map(|y| y.to_string())),
                        ("birth_place", s(txt(p, "BirthPlace"))),
                        ("birth_country", s(txt(p, "BirthCountry"))),
                        ("birth_voivodeship", s(txt(p, "BirthVoivodeship"))),
                        ("death_date", s(txt(p, "DeathDate"))),
                        ("death_place", s(txt(p, "DeathPlace"))),
                        ("death_country", s(txt(p, "DeathCountry"))),
                        ("death_voivodeship", s(txt(p, "DeathVoivodeship"))),
                        ("death_cemetery", s(txt(p, "DeathCemetery"))),
                        ("notes", s(txt(p, "Notes"))),
                        ("birth_street", s(txt(p, "BirthStreet"))),
                        ("birth_house_number", s(txt(p, "BirthHouseNumber"))),
                        ("birth_flat_number", s(txt(p, "BirthFlatNumber"))),
                        ("death_street", s(txt(p, "DeathStreet"))),
                        ("death_house_number", s(txt(p, "DeathHouseNumber"))),
                        ("death_flat_number", s(txt(p, "DeathFlatNumber"))),
                    ],
                ),
            )?;
        }
        for (pid, links) in &tree_of_person {
            let Some(p) = person_by_id.get(pid) else { continue };
            for (tid, _) in links {
                let folder = txt(p, "FolderPath");
                let rel = if folder.is_empty() {
                    String::new()
                } else {
                    roots.rel(&folder).unwrap_or_else(|| {
                        unmapped_paths.push(folder.clone());
                        String::new()
                    })
                };
                up(
                    "tree_persons",
                    rec(
                        Uuid::now_v7(),
                        ts(p, "CreatedAt"),
                        vec![
                            ("tree_id", ids.trees.get(tid).map(|u| u.to_string())),
                            ("person_id", ids.persons.get(pid).map(|u| u.to_string())),
                            ("folder_path", s(rel)),
                            ("gedcom_id", s(txt(p, "GedcomId"))),
                        ],
                    ),
                )?;
            }
        }
        for src in &sources {
            let id = ids.sources[&int(src, "Id").unwrap_or(0)];
            let fp = txt(src, "FilePath");
            let path = if fp.is_empty() {
                String::new()
            } else {
                match roots.rel(&fp) {
                    Some(rel) => {
                        if opts.copy_files && !stats.index.contains_key(&rel.to_lowercase()) {
                            missing_files.push(rel.clone());
                        }
                        rel
                    }
                    None => fp,
                }
            };
            up(
                "sources",
                rec(
                    id,
                    ts(src, "AccessedAt"),
                    vec![
                        ("name", s(txt(src, "Name"))),
                        ("kind", s(txt(src, "Type"))),
                        ("file_path", s(path)),
                        ("url", s(txt(src, "Url"))),
                        ("notes", s(txt(src, "Notes"))),
                        ("person_id", opt_id(&ids.persons, src, "PersonId")),
                        ("repository", s(txt(src, "Repository"))),
                        ("reference", s(txt(src, "Reference"))),
                        ("accessed_at", s(txt(src, "AccessedAt"))),
                    ],
                ),
            )?;
        }
        for r in &relationships {
            let id = ids.relationships[&int(r, "Id").unwrap_or(0)];
            up(
                "relationships",
                rec(
                    id,
                    chrono::Utc::now().to_rfc3339(),
                    vec![
                        ("person1_id", opt_id(&ids.persons, r, "Person1Id")),
                        ("person2_id", opt_id(&ids.persons, r, "Person2Id")),
                        ("kind", s(txt(r, "Type"))),
                        ("date", s(txt(r, "Date"))),
                        ("place", s(txt(r, "Place"))),
                        ("notes", s(txt(r, "Notes"))),
                        ("source_id", opt_id(&ids.sources, r, "SourceId")),
                    ],
                ),
            )?;
        }
        for r in &residences {
            up(
                "residences",
                rec(
                    ids.residences[&int(r, "Id").unwrap_or(0)],
                    chrono::Utc::now().to_rfc3339(),
                    vec![
                        ("person_id", opt_id(&ids.persons, r, "PersonId")),
                        ("street", s(txt(r, "Street"))),
                        ("house_number", s(txt(r, "HouseNumber"))),
                        ("flat_number", s(txt(r, "FlatNumber"))),
                        ("city", s(txt(r, "City"))),
                        ("region", s(txt(r, "Region"))),
                        ("country", s(txt(r, "Country"))),
                        ("latitude", real(r, "Latitude")),
                        ("longitude", real(r, "Longitude")),
                        ("date_from", s(txt(r, "DateFrom"))),
                        ("date_to", s(txt(r, "DateTo"))),
                        ("reason", s(txt(r, "ReasonOfMove"))),
                        ("year_from", int(r, "YearFrom").map(|y| y.to_string())),
                        ("year_to", int(r, "YearTo").map(|y| y.to_string())),
                        ("reason_details", s(txt(r, "ReasonDetails"))),
                        ("notes", s(txt(r, "Notes"))),
                        ("source_id", opt_id(&ids.sources, r, "SourceId")),
                    ],
                ),
            )?;
        }
        for e in &events {
            let id = ids.events[&int(e, "Id").unwrap_or(0)];
            up(
                "events",
                rec(
                    id,
                    chrono::Utc::now().to_rfc3339(),
                    vec![
                        ("person_id", opt_id(&ids.persons, e, "PersonId")),
                        ("kind", s(txt(e, "Type"))),
                        ("date", s(txt(e, "Date"))),
                        ("place", s(txt(e, "Place"))),
                        ("notes", s(txt(e, "Description"))),
                        ("source_id", opt_id(&ids.sources, e, "SourceId")),
                    ],
                ),
            )?;
        }
        for pa in &participants {
            up(
                "event_participants",
                rec(
                    ids.participants[&int(pa, "Id").unwrap_or(0)],
                    chrono::Utc::now().to_rfc3339(),
                    vec![
                        ("role", s(txt(pa, "Role"))),
                        ("person_id", opt_id(&ids.persons, pa, "PersonId")),
                        ("name", s(txt(pa, "Name"))),
                        ("event_id", opt_id(&ids.events, pa, "EventId")),
                        ("relationship_id", opt_id(&ids.relationships, pa, "RelationshipId")),
                        ("notes", s(txt(pa, "Notes"))),
                    ],
                ),
            )?;
        }
        for m in &media {
            let abs = txt(m, "FilePath");
            let Some(rel) = roots.rel(&abs) else {
                unmapped_paths.push(abs);
                continue;
            };
            let (sha, size) = match stats.index.get(&rel.to_lowercase()) {
                Some((h, sz)) => (h.clone(), *sz),
                None => {
                    missing_files.push(rel.clone());
                    (String::new(), 0)
                }
            };
            up(
                "media_files",
                rec(
                    ids.media[&int(m, "Id").unwrap_or(0)],
                    ts(m, "UploadedAt"),
                    vec![
                        ("person_id", opt_id(&ids.persons, m, "PersonId")),
                        ("file_path", s(rel)),
                        ("kind", s(txt(m, "Type"))),
                        ("description", s(txt(m, "Description"))),
                        ("date", s(txt(m, "DocumentDate"))),
                        ("certificate_type", s(txt(m, "CertificateType"))),
                        ("sha256", s(sha)),
                        ("size", Some(size.to_string())),
                    ],
                ),
            )?;
        }
        let pid = |r: &Row| opt_id(&ids.persons, r, "PersonId");
        let id_of = |m: &HashMap<i64, Uuid>, r: &Row| m[&int(r, "Id").unwrap_or(0)];
        for r in &leads {
            up(
                "research_leads",
                rec(
                    id_of(&ids.leads, r),
                    chrono::Utc::now().to_rfc3339(),
                    vec![("person_id", pid(r)), ("text", s(txt(r, "Text"))), ("url", s(txt(r, "Url")))],
                ),
            )?;
        }
        for r in &questions {
            up(
                "research_questions",
                rec(
                    id_of(&ids.questions, r),
                    ts(r, "CreatedAt"),
                    vec![
                        ("person_id", pid(r)),
                        ("question", s(txt(r, "Question"))),
                        ("status", s(txt(r, "Status"))),
                        ("answer", s(txt(r, "Answer"))),
                        ("created_on", s(day(r, "CreatedAt"))),
                        ("closed_on", s(day(r, "ClosedAt"))),
                    ],
                ),
            )?;
        }
        for r in &research_log {
            up(
                "research_log",
                rec(
                    id_of(&ids.log, r),
                    ts(r, "SearchedAt"),
                    vec![
                        ("person_id", pid(r)),
                        ("question_id", opt_id(&ids.questions, r, "QuestionId")),
                        ("searched_on", s(day(r, "SearchedAt"))),
                        ("searched_where", s(txt(r, "Where"))),
                        ("outcome", s(txt(r, "Outcome"))),
                        ("notes", s(txt(r, "Notes"))),
                        ("source_id", opt_id(&ids.sources, r, "SourceId")),
                    ],
                ),
            )?;
        }
        for r in &review {
            up(
                "review_items",
                rec(
                    id_of(&ids.review, r),
                    ts(r, "CreatedAt"),
                    vec![
                        ("person_id", pid(r)),
                        ("kind", s(txt(r, "Kind"))),
                        ("description", s(txt(r, "Description"))),
                        ("status", s(txt(r, "Status"))),
                        ("origin", s(txt(r, "Origin"))),
                        ("notes", s(txt(r, "Notes"))),
                        ("created_on", s(day(r, "CreatedAt"))),
                        ("resolved_on", s(day(r, "ResolvedAt"))),
                    ],
                ),
            )?;
        }
        for r in &comments {
            up(
                "person_comments",
                rec(
                    id_of(&ids.comments, r),
                    ts(r, "CreatedAt"),
                    vec![
                        ("person_id", pid(r)),
                        ("text", s(txt(r, "Text"))),
                        ("author", s(txt(r, "Author"))),
                        ("created_on", s(day(r, "CreatedAt"))),
                        ("updated_on", s(day(r, "UpdatedAt"))),
                        ("origin", s(txt(r, "Origin"))),
                        ("external_id", s(txt(r, "ExternalId"))),
                        ("external_status", s(txt(r, "ExternalStatus"))),
                        ("external_version", int(r, "ExternalVersion").map(|v| v.to_string())),
                        ("remark", s(txt(r, "Remark"))),
                    ],
                ),
            )?;
        }
        for r in &marks {
            up(
                "photo_face_marks",
                rec(
                    id_of(&ids.marks, r),
                    ts(r, "CreatedAt"),
                    vec![
                        ("person_id", pid(r)),
                        ("file_length", int(r, "FileLength").map(|v| v.to_string())),
                        ("file_hash", s(txt(r, "FileHash"))),
                        ("file_name", s(txt(r, "FileName"))),
                        ("x", int(r, "X").map(|v| v.to_string())),
                        ("y", int(r, "Y").map(|v| v.to_string())),
                        ("w", int(r, "W").map(|v| v.to_string())),
                        ("h", int(r, "H").map(|v| v.to_string())),
                    ],
                ),
            )?;
        }
        for r in &faces {
            up(
                "face_embeddings",
                rec(
                    id_of(&ids.faces, r),
                    ts(r, "CreatedAt"),
                    vec![
                        ("person_id", pid(r)),
                        ("model_name", s(txt(r, "ModelName"))),
                        ("dim", int(r, "Dim").map(|v| v.to_string())),
                        ("vector_b64", s(txt(r, "Vector"))),
                        ("is_negative", flag(r, "IsNegative")),
                        ("confirmed", flag(r, "Confirmed")),
                        ("quality", real(r, "Quality")),
                        ("source_file", s(txt(r, "SourceFile"))),
                        ("face_box", s(txt(r, "FaceBox"))),
                        ("created_by", s(txt(r, "CreatedBy"))),
                    ],
                ),
            )?;
        }
        for r in &books {
            up(
                "scan_books",
                rec(
                    id_of(&ids.books, r),
                    ts(r, "CreatedAt"),
                    vec![
                        ("folder_path", s(txt(r, "FolderPath"))),
                        ("name", s(txt(r, "Name"))),
                        ("file_count", int(r, "FileCount").map(|v| v.to_string())),
                        ("last_file_name", s(txt(r, "LastFileName"))),
                        ("last_page", int(r, "LastPage").map(|v| v.to_string())),
                        ("last_opened_at", s(txt(r, "LastOpenedAt"))),
                    ],
                ),
            )?;
        }
        for r in &scan_files {
            up(
                "scan_files",
                rec(
                    id_of(&ids.files, r),
                    ts(r, "AddedAt"),
                    vec![
                        ("book_id", opt_id(&ids.books, r, "BookId")),
                        ("file_name", s(txt(r, "FileName"))),
                        ("sort_index", int(r, "SortIndex").map(|v| v.to_string())),
                        ("missing", flag(r, "Missing")),
                    ],
                ),
            )?;
        }
        for r in &bookmarks {
            up(
                "scan_bookmarks",
                rec(
                    id_of(&ids.bookmarks, r),
                    ts(r, "CreatedAt"),
                    vec![
                        ("book_id", opt_id(&ids.books, r, "BookId")),
                        ("file_name", s(txt(r, "FileName"))),
                        ("page", int(r, "Page").map(|v| v.to_string())),
                        ("kind", s(txt(r, "Kind"))),
                        ("note", s(txt(r, "Note"))),
                    ],
                ),
            )?;
        }
        // Mapping of the old Ids (MSSQL) -> UUID, so that later top-ups do not have to guess.
        for (table, map) in [
            ("trees", &ids.trees),
            ("persons", &ids.persons),
            ("sources", &ids.sources),
            ("relationships", &ids.relationships),
            ("events", &ids.events),
            ("residences", &ids.residences),
            ("event_participants", &ids.participants),
            ("media_files", &ids.media),
            ("research_leads", &ids.leads),
            ("research_questions", &ids.questions),
            ("research_log", &ids.log),
            ("review_items", &ids.review),
            ("person_comments", &ids.comments),
            ("photo_face_marks", &ids.marks),
            ("face_embeddings", &ids.faces),
            ("scan_books", &ids.books),
            ("scan_files", &ids.files),
            ("scan_bookmarks", &ids.bookmarks),
        ] {
            let pairs: Vec<(i64, Uuid)> = map.iter().map(|(k, v)| (*k, *v)).collect();
            db.record_legacy_ids("mssql", table, &pairs)?;
        }
        db.set_meta("migrated_from", "MSSQL GenealogyDB (zrzut JSON)")?;
        Ok(())
    });
    result.map_err(|e| format!("Zapis do bazy nie powiódł się, nic nie zostało zapisane: {e}"))?;
    rep.info("Dane zapisane w bazie SQLite (jedna transakcja).");

    // 4. Weryfikacja.
    let count = |t: &str| db.raw_rows(t).map(|r| r.len()).unwrap_or(0);
    for (table, expected) in [
        ("trees", trees.len()),
        ("persons", persons.len()),
        ("tree_persons", tree_persons.len()),
        ("relationships", relationships.len()),
        ("residences", residences.len()),
        ("events", events.len()),
        ("event_participants", participants.len()),
        ("sources", sources.len()),
        ("media_files", media.len()),
        ("research_leads", leads.len()),
        ("research_questions", questions.len()),
        ("research_log", research_log.len()),
        ("review_items", review.len()),
        ("person_comments", comments.len()),
        ("photo_face_marks", marks.len()),
        ("face_embeddings", faces.len()),
        ("scan_books", books.len()),
        ("scan_files", scan_files.len()),
        ("scan_bookmarks", bookmarks.len()),
    ] {
        rep.check(count(table) == expected, format!("{table}: w bazie {} / w zrzucie {expected}", count(table)));
    }
    rep.check(unmapped_paths.is_empty(), format!("ścieżki spoza folderów drzew: {}", unmapped_paths.len()));
    for p in unmapped_paths.iter().take(10) {
        rep.info(format!("    {p}"));
    }
    if opts.copy_files {
        // a media file and a source may point at the same file: count it once
        missing_files.sort_by_key(|p| p.to_lowercase());
        missing_files.dedup_by_key(|p| p.to_lowercase());
        rep.check(missing_files.is_empty(), format!("pliki z bazy obecne w skopiowanych folderach: brakuje {}", missing_files.len()));
        for p in missing_files.iter().take(10) {
            rep.info(format!("    {p}"));
        }
        let skip = opts.skip_underscore_dirs;
        let src_files: usize = trees.iter().filter_map(|t| count_files(&disk_path(&txt(t, "RootFolderPath")), skip)).sum();
        rep.check(
            src_files + stats.referenced == stats.files,
            format!("pliki w źródle {src_files} + wskazane z katalogów roboczych {} = skopiowane {}", stats.referenced, stats.files),
        );
    }

    // Field-by-field comparison: people.
    let db_persons: HashMap<String, RawRow> =
        db.raw_rows("persons").map_err(|e| e.to_string())?.into_iter().map(|r| (r.id.clone(), r)).collect();
    let mut bad = 0;
    for p in &persons {
        let Some(row) = ids.persons.get(&int(p, "Id").unwrap_or(0)).and_then(|u| db_persons.get(&u.to_string())) else {
            bad += 1;
            continue;
        };
        for (col, src) in [
            ("first_name", "FirstName"),
            ("last_name", "LastName"),
            ("maiden_name", "MaidenName"),
            ("birth_date", "BirthDate"),
            ("death_date", "DeathDate"),
            ("birth_place", "BirthPlace"),
            ("death_place", "DeathPlace"),
            ("notes", "Notes"),
            ("birth_street", "BirthStreet"),
            ("death_cemetery", "DeathCemetery"),
        ] {
            if row.fields.get(col).cloned().flatten().unwrap_or_default() != txt(p, src) {
                bad += 1;
            }
        }
    }
    rep.check(bad == 0, format!("osoby: porównanie pole po polu, różnic {bad}"));

    // Consistency of references.
    let db_rel = db.raw_rows("relationships").map_err(|e| e.to_string())?;
    let person_ids: std::collections::HashSet<&String> = db_persons.keys().collect();
    let dangling = db_rel
        .iter()
        .filter(|r| {
            ["person1_id", "person2_id"]
                .iter()
                .any(|k| !r.fields.get(*k).cloned().flatten().map(|v| person_ids.contains(&v)).unwrap_or(false))
        })
        .count();
    rep.check(dangling == 0, format!("relacje wskazujące na nieistniejące osoby: {dangling}"));
    let source_ids: std::collections::HashSet<String> =
        db.raw_rows("sources").map_err(|e| e.to_string())?.into_iter().map(|r| r.id).collect();
    let bad_src = db
        .raw_rows("events")
        .map_err(|e| e.to_string())?
        .iter()
        .filter(|r| r.fields.get("source_id").cloned().flatten().map(|v| !source_ids.contains(&v)).unwrap_or(false))
        .count();
    rep.check(bad_src == 0, format!("zdarzenia ze źródłem spoza tabeli źródeł: {bad_src}"));
    let problems = db.integrity_problems().map_err(|e| e.to_string())?;
    rep.check(problems.is_empty(), "kontrola spójności SQLite (PRAGMA integrity_check)".to_string());

    let mapped = db.legacy_id_map("mssql", "persons").map(|m| m.len()).unwrap_or(0);
    rep.check(mapped == persons.len(), format!("mapowanie dawnych Id osób zapisane: {mapped} / {}", persons.len()));
    rep.info("Wszystkie tabele ze zrzutu zostały przeniesione (poza AppInfo, które nie ma odpowiednika).");
    Ok(rep)
}

fn count_files(root: &Path, skip_underscore: bool) -> Option<usize> {
    let rd = fs::read_dir(root).ok()?;
    let mut n = 0;
    for e in rd.flatten() {
        let ty = e.file_type().ok()?;
        if ty.is_dir() {
            if skip_underscore && e.file_name().to_string_lossy().starts_with('_') {
                continue;
            }
            n += count_files(&e.path(), skip_underscore).unwrap_or(0);
        } else if ty.is_file() {
            n += 1;
        }
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, json: &str) {
        fs::write(dir.join(format!("{name}.json")), json).unwrap();
    }

    /// A miniature dump: two trees, three people, relationships, a residence, an event with a source, a participant, a file on disk.
    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Dane").join("Rodzina_Testowa");
        fs::create_dir_all(root.join("Kowalski/Kowalski_Jan_1890/dokumenty")).unwrap();
        fs::create_dir_all(root.join("Kowalski/Pusty_Folder")).unwrap();
        fs::write(root.join("Kowalski/Kowalski_Jan_1890/dokumenty/akt.jpg"), b"JPEGDATA").unwrap();
        let rp = root.to_string_lossy().replace('/', "\\");
        let dump = tmp.path().join("zrzut");
        fs::create_dir_all(&dump).unwrap();
        let esc = |s: &str| s.replace('\\', "\\\\");
        write(
            &dump,
            "FamilyTrees",
            &format!(
                r#"[{{"Id":2,"Name":"Rodzina Testowa","Description":"opis","RootFolderPath":"{}","CreatedAt":"2026-07-16T10:00:00.1234567"}}]"#,
                esc(&rp)
            ),
        );
        write(
            &dump,
            "Persons",
            &format!(
                r#"[
          {{"Id":10,"FirstName":"Jan","LastName":"Kowalski","MaidenName":null,"Gender":"Male","BirthDate":"ok. 1890","DeathDate":null,"BirthPlace":"Lipnica","DeathPlace":null,"BirthYear":1890,"Notes":"n","GedcomId":"I1","FolderPath":"{p}\\Kowalski\\Kowalski_Jan_1890","CreatedAt":"2026-07-16T10:00:00","BirthStreet":null,"DeathCemetery":null}},
          {{"Id":11,"FirstName":"Anna","LastName":"Kowalska","MaidenName":"Nowak","Gender":"Female","BirthDate":null,"BirthYear":null,"FolderPath":null,"CreatedAt":"2026-07-16T10:00:00"}},
          {{"Id":12,"FirstName":"Piotr","LastName":"Kowalski","Gender":"cos","FolderPath":"{p}\\Kowalski\\Pusty_Folder","CreatedAt":"2026-07-16T10:00:00"}}]"#,
                p = esc(&rp)
            ),
        );
        write(
            &dump,
            "TreePersons",
            r#"[{"FamilyTreeId":2,"PersonId":10,"Role":null},{"FamilyTreeId":2,"PersonId":11,"Role":null},{"FamilyTreeId":2,"PersonId":12,"Role":null}]"#,
        );
        write(
            &dump,
            "Sources",
            &format!(
                r#"[{{"Id":5,"Name":"Akt chrztu","Type":"Document","FilePath":"{p}\\Kowalski\\Kowalski_Jan_1890\\dokumenty\\akt.jpg","PersonId":10,"AccessedAt":"2026-08-01T00:00:00"}},{{"Id":6,"Name":"Ksiega","Type":"Document","FilePath":"D:\\Ksiegi\\M\\1.jpg","PersonId":null}}]"#,
                p = esc(&rp)
            ),
        );
        write(
            &dump,
            "Relationships",
            r#"[{"Id":1,"Person1Id":10,"Person2Id":11,"Type":"Spouse","Date":"1915","Place":"Lipnica","SourceId":5},{"Id":2,"Person1Id":10,"Person2Id":12,"Type":"ParentChild"}]"#,
        );
        write(
            &dump,
            "Residences",
            r#"[{"Id":1,"PersonId":10,"Street":"Długa","HouseNumber":"12","City":"Lipnica","Latitude":49.8906555,"Longitude":19.6,"ReasonOfMove":"Birth","YearFrom":1890}]"#,
        );
        write(
            &dump,
            "Events",
            r#"[{"Id":1,"PersonId":10,"Type":"Baptism","Date":"1890","Place":"Lipnica","Description":"opis","SourceId":5}]"#,
        );
        write(
            &dump,
            "EventParticipants",
            r#"[{"Id":1,"Role":"Godparent","PersonId":null,"Name":"Maria","EventId":1,"RelationshipId":null},{"Id":2,"Role":"Witness","PersonId":12,"EventId":null,"RelationshipId":1}]"#,
        );
        write(
            &dump,
            "MediaFiles",
            &format!(
                r#"[{{"Id":1,"PersonId":10,"FileName":"akt.jpg","FilePath":"{p}\\Kowalski\\Kowalski_Jan_1890\\dokumenty\\akt.jpg","Type":"Document","CertificateType":"BirthCertificate","Description":"akt","DocumentDate":"1890","UploadedAt":"2026-07-20T11:00:00"}}]"#,
                p = esc(&rp)
            ),
        );
        let out = tmp.path().join("nowe_dane");
        (tmp, dump, out)
    }

    #[test]
    fn pelna_migracja_miniaturowego_zrzutu() {
        let (_tmp, dump, out) = fixture();
        let rep = migrate(&dump, &out, &Options { copy_files: true, skip_underscore_dirs: true }).unwrap();
        assert!(rep.problems.is_empty(), "problemy: {:?}\n{}", rep.problems, rep.lines.join("\n"));
        // files and folders (also an empty one) copied under the source tree folder name
        assert_eq!(fs::read(out.join("Rodzina_Testowa/Kowalski/Kowalski_Jan_1890/dokumenty/akt.jpg")).unwrap(), b"JPEGDATA");
        assert!(out.join("Rodzina_Testowa/Kowalski/Pusty_Folder").is_dir());
        let db = Db::open(&out.join("genea.sqlite")).unwrap();
        // relative paths, sha256 and file size
        let m = &db.raw_rows("media_files").unwrap()[0];
        assert_eq!(m.fields["file_path"].as_deref(), Some("Rodzina_Testowa/Kowalski/Kowalski_Jan_1890/dokumenty/akt.jpg"));
        assert_eq!(m.fields["size"].as_deref(), Some("8"));
        assert_eq!(m.fields["sha256"].as_deref().unwrap().len(), 64);
        // a source inside the tree folder → relative, outside → unchanged
        let srcs = db.raw_rows("sources").unwrap();
        assert!(srcs
            .iter()
            .any(|r| r.fields["file_path"].as_deref() == Some("Rodzina_Testowa/Kowalski/Kowalski_Jan_1890/dokumenty/akt.jpg")));
        assert!(srcs.iter().any(|r| r.fields["file_path"].as_deref() == Some("D:\\Ksiegi\\M\\1.jpg")));
        // people: unknown gender, empty → "", person folder and gedcom id in tree_persons
        let p: Vec<_> = db.raw_rows("persons").unwrap();
        assert_eq!(p.iter().filter(|r| r.fields["gender"].as_deref() == Some("Unknown")).count(), 1);
        let tps = db.raw_rows("tree_persons").unwrap();
        assert!(tps.iter().any(|r| r.fields["gedcom_id"].as_deref() == Some("I1")
            && r.fields["folder_path"].as_deref() == Some("Rodzina_Testowa/Kowalski/Kowalski_Jan_1890")));
        assert!(tps.iter().any(|r| r.fields["folder_path"].as_deref() == Some(""))); // a person without a folder
                                                                                     // relationships and links
        let rels = db.raw_rows("relationships").unwrap();
        assert!(rels.iter().any(|r| r.fields["kind"].as_deref() == Some("Spouse") && r.fields["source_id"].is_some()));
        let parts = db.raw_rows("event_participants").unwrap();
        assert_eq!(parts.iter().filter(|r| r.fields["event_id"].is_some()).count(), 1);
        assert_eq!(parts.iter().filter(|r| r.fields["relationship_id"].is_some() && r.fields["person_id"].is_some()).count(), 1);
        let res = &db.raw_rows("residences").unwrap()[0];
        assert_eq!(res.fields["latitude"].as_deref(), Some("49.8906555"));
        assert_eq!(res.fields["house_number"].as_deref(), Some("12"));
        assert_eq!(res.fields["year_from"].as_deref(), Some("1890"));
        assert_eq!(db.raw_rows("trees").unwrap()[0].fields["description"].as_deref(), Some("opis"));
        // tree folder = source folder name (not the tree name), so new people land next to the existing ones
        assert_eq!(db.list_trees().unwrap()[0].folder, "Rodzina_Testowa");
    }

    #[test]
    fn migruje_tabele_badawcze_i_zapisuje_mapowanie_id() {
        let (_tmp, dump, out) = fixture();
        write(&dump, "ResearchLeads", r#"[{"Id":1,"PersonId":10,"Text":"AP Szczecin","Url":"https://x.pl"}]"#);
        write(
            &dump,
            "ResearchQuestions",
            r#"[{"Id":7,"PersonId":10,"Question":"Gdzie księgi?","Status":"Answered","Answer":"LVIA","CreatedAt":"2026-08-07T00:00:00.0000000","ClosedAt":"2026-08-08T00:00:00.0000000"}]"#,
        );
        write(
            &dump,
            "ResearchLog",
            r#"[{"Id":1,"PersonId":10,"QuestionId":7,"SearchedAt":"2026-08-07T00:00:00.0000000","Where":"epaveldas","Outcome":"NotFound","Notes":"nie ma","SourceId":5}]"#,
        );
        write(
            &dump,
            "ReviewItems",
            r#"[{"Id":1,"PersonId":10,"Kind":"Dziecko po śmierci rodzica","Description":"opis","Status":"Open","Origin":"kontrola","Notes":"","CreatedAt":"2026-07-25T14:33:02.8938453","ResolvedAt":null}]"#,
        );
        write(
            &dump,
            "ScanBooks",
            r#"[{"Id":3,"FolderPath":"D:\\Ksiegi\\M","Name":"Lipnica M","FileCount":78,"LastFileName":"P1.JPG","LastPage":1,"LastOpenedAt":"2026-09-19T16:49:18","CreatedAt":"2026-08-21T21:13:54"}]"#,
        );
        write(
            &dump,
            "ScanFiles",
            r#"[{"Id":159,"BookId":3,"FileName":"P1.JPG","SortIndex":0,"AddedAt":"2026-08-21T21:13:54","Missing":false}]"#,
        );
        write(
            &dump,
            "ScanBookmarks",
            r#"[{"Id":8,"BookId":3,"FileName":"P1.JPG","Page":1,"Kind":"ToCheck","Note":"wrócić","CreatedAt":"2026-08-22T11:53:18"}]"#,
        );
        write(
            &dump,
            "FaceEmbeddings",
            r#"[{"Id":4,"PersonId":10,"ModelName":"sface","Dim":128,"Vector":"AAAA","IsNegative":false,"Confirmed":true,"Quality":0.89,"SourceFile":"x.jpg","FaceBox":"1,2,3,4","CreatedBy":"Retusz"}]"#,
        );
        let rep = migrate(&dump, &out, &Options { copy_files: false, skip_underscore_dirs: true }).unwrap();
        assert!(
            rep.problems.is_empty() || rep.problems.iter().all(|p| p.contains("brakuje") || p.contains("pliki w źródle")),
            "{:?}",
            rep.problems
        );
        let db = Db::open(&out.join("genea.sqlite")).unwrap();
        let q = &db.raw_rows("research_questions").unwrap()[0];
        assert_eq!(
            (q.fields["status"].as_deref(), q.fields["created_on"].as_deref(), q.fields["closed_on"].as_deref()),
            (Some("Answered"), Some("2026-08-07"), Some("2026-08-08"))
        );
        let l = &db.raw_rows("research_log").unwrap()[0];
        assert_eq!(l.fields["question_id"].as_deref(), Some(q.id.as_str())); // link to the question remapped
        assert!(l.fields["source_id"].is_some()); // and to the source
        let ri = &db.raw_rows("review_items").unwrap()[0];
        assert_eq!(
            (ri.fields["kind"].as_deref(), ri.fields["resolved_on"].as_deref(), ri.fields["created_on"].as_deref()),
            (Some("Dziecko po śmierci rodzica"), Some(""), Some("2026-07-25"))
        );
        let sb = &db.raw_rows("scan_books").unwrap()[0];
        let sf = &db.raw_rows("scan_files").unwrap()[0];
        assert_eq!((sf.fields["book_id"].as_deref(), sf.fields["missing"].as_deref()), (Some(sb.id.as_str()), Some("0")));
        let fe = &db.raw_rows("face_embeddings").unwrap()[0];
        assert_eq!(
            (fe.fields["confirmed"].as_deref(), fe.fields["is_negative"].as_deref(), fe.fields["quality"].as_deref()),
            (Some("1"), Some("0"), Some("0.89"))
        );
        // mapowanie dawnych Id: osoba 10 i pytanie 7 odnajdywalne
        let persons = db.legacy_id_map("mssql", "persons").unwrap();
        let qmap = db.legacy_id_map("mssql", "research_questions").unwrap();
        assert!(persons.contains_key(&10) && persons.contains_key(&11) && persons.contains_key(&12));
        assert_eq!(qmap[&7].to_string(), q.id);
        assert_eq!(db.list_leads(persons[&10]).unwrap()[0].text, "AP Szczecin");
    }
    #[test]
    fn odmawia_na_niepustym_katalogu_i_istniejacej_bazie() {
        let (_tmp, dump, out) = fixture();
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("cos.txt"), b"x").unwrap();
        assert!(migrate(&dump, &out, &Options { copy_files: false, skip_underscore_dirs: true }).unwrap_err().contains("nie jest pusty"));
    }

    #[test]
    fn plik_z_bazy_bez_pliku_na_dysku_jest_zglaszany() {
        let (_tmp, dump, out) = fixture();
        fs::remove_file(
            disk_path(&txt(&load(&dump, "FamilyTrees", true).unwrap()[0], "RootFolderPath"))
                .join("Kowalski/Kowalski_Jan_1890/dokumenty/akt.jpg"),
        )
        .unwrap();
        let rep = migrate(&dump, &out, &Options { copy_files: true, skip_underscore_dirs: true }).unwrap();
        assert!(rep.problems.iter().any(|p| p.contains("brakuje 1")), "{:?}", rep.problems);
    }

    #[test]
    fn katalog_roboczy_pominiety_ale_wskazane_pliki_skopiowane() {
        let (_tmp, dump, out) = fixture();
        let root = disk_path(&txt(&load(&dump, "FamilyTrees", true).unwrap()[0], "RootFolderPath"));
        fs::create_dir_all(root.join("_Badania/Skany")).unwrap();
        fs::write(root.join("_Badania/notatki.md"), b"robocze").unwrap();
        fs::write(root.join("_Badania/Skany/akt2.jpg"), b"AKT2").unwrap();
        let abs = root.join("_Badania").join("Skany").join("akt2.jpg").to_string_lossy().replace('/', "\\").replace('\\', "\\\\");
        write(&dump, "Sources", &format!(r#"[{{"Id":5,"Name":"Akt","Type":"Document","FilePath":"{abs}","PersonId":10}}]"#));
        let rep = migrate(&dump, &out, &Options { copy_files: true, skip_underscore_dirs: true }).unwrap();
        assert!(rep.problems.is_empty(), "problemy: {:?}\n{}", rep.problems, rep.lines.join("\n"));
        assert!(!out.join("Rodzina_Testowa/_Badania/notatki.md").exists());
        assert_eq!(fs::read(out.join("Rodzina_Testowa/_Badania/Skany/akt2.jpg")).unwrap(), b"AKT2");
        let db = Db::open(&out.join("genea.sqlite")).unwrap();
        let s = &db.raw_rows("sources").unwrap()[0];
        assert_eq!(s.fields["file_path"].as_deref(), Some("Rodzina_Testowa/_Badania/Skany/akt2.jpg"));
    }

    #[test]
    fn sciezki_wzgledne_bez_wzgledu_na_wielkosc_liter_i_ukosniki() {
        let r = Roots {
            items: vec![("D:/Dane/Rodzina_Wróblewskich".into(), "d:/dane/rodzina_wróblewskich".into(), "Rodzina_Wróblewskich".into())],
        };
        assert_eq!(r.rel("d:\\dane\\Rodzina_Wróblewskich\\A\\b.jpg").as_deref(), Some("Rodzina_Wróblewskich/A/b.jpg"));
        assert_eq!(r.rel("D:\\Dane\\Rodzina_Wróblewskich").as_deref(), Some("Rodzina_Wróblewskich"));
        assert_eq!(r.rel("D:\\Dane\\Inne\\x.jpg"), None);
        assert_eq!(r.rel("D:\\Dane\\Rodzina_Wróblewskich2\\x.jpg"), None);
    }
}
