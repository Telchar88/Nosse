// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The location pointer `location.json` in the fixed per-account application directory (`%APPDATA%\pl.nosse.app`).
//!
//! Two directories can be configured independently:
//! - `data_dir` — the person folders with photos, scans and documents (database paths are relative to it);
//! - `db_dir` — the database, `settings.json` and the default backup folder.
//!
//! Without `db_dir` the database lives in `data_dir`, as in installations that predate the split. The file lies in a per-account
//! directory, so every Windows account has its own pointer, its own database and its own files — nothing is shared between accounts.
//! Shared by Nosse and Nosse Foto, so both always agree on where the data is.

use std::path::{Path, PathBuf};

pub const POINTER_FILE: &str = "location.json";

/// What `location.json` holds; `None` = use the default.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Pointer {
    pub data_dir: Option<PathBuf>,
    pub db_dir: Option<PathBuf>,
}

fn path_of(v: &serde_json::Value, key: &str) -> Option<PathBuf> {
    v[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// Reads the pointer; a missing or unreadable file means "defaults".
pub fn read(default_dir: &Path) -> Pointer {
    let v = std::fs::read_to_string(default_dir.join(POINTER_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .unwrap_or_default();
    Pointer { data_dir: path_of(&v, "data_dir"), db_dir: path_of(&v, "db_dir") }
}

/// Writes the pointer; an all-default pointer removes the file (back to the default directory).
pub fn write(default_dir: &Path, p: &Pointer) -> std::io::Result<()> {
    let file = default_dir.join(POINTER_FILE);
    if p.data_dir.is_none() && p.db_dir.is_none() {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let mut v = serde_json::Map::new();
    if let Some(d) = &p.data_dir {
        v.insert("data_dir".into(), d.display().to_string().into());
    }
    if let Some(d) = &p.db_dir {
        v.insert("db_dir".into(), d.display().to_string().into());
    }
    std::fs::create_dir_all(default_dir)?;
    std::fs::write(file, serde_json::to_string_pretty(&serde_json::Value::Object(v))?)
}

/// The effective `(data_dir, db_dir)` according to the pointer. Creates nothing.
pub fn dirs(default_dir: &Path) -> (PathBuf, PathBuf) {
    let p = read(default_dir);
    let data = p.data_dir.unwrap_or_else(|| default_dir.to_path_buf());
    let db = p.db_dir.unwrap_or_else(|| data.clone());
    (data, db)
}

/// Remembers that this account already has a database, so that its later absence is not taken for a first start.
pub const MARK_FILE: &str = "database.json";
const DB_FILE: &str = "genea.sqlite";

/// Called after the database was opened successfully.
pub fn mark_database(default_dir: &Path) {
    let file = default_dir.join(MARK_FILE);
    if !file.exists() {
        let _ = std::fs::write(file, "{}");
    }
}

/// The user deliberately starts in a place without a database (it will be created there).
pub fn forget_database(default_dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(default_dir.join(MARK_FILE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The database that should be there but is not: this account already had one, or its configured folder is gone (a disconnected
/// drive, a renamed folder). Then no program may quietly create an empty one in its place.
pub fn missing_database(default_dir: &Path) -> Option<PathBuf> {
    let db_dir = dirs(default_dir).1;
    let file = db_dir.join(DB_FILE);
    let folder_gone = db_dir != default_dir && !db_dir.is_dir();
    (!file.exists() && (default_dir.join(MARK_FILE).exists() || folder_gone)).then_some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_without_a_file() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(read(t.path()), Pointer::default());
        assert_eq!(dirs(t.path()), (t.path().to_path_buf(), t.path().to_path_buf()));
    }

    #[test]
    fn database_follows_files_unless_set_separately() {
        let t = tempfile::tempdir().unwrap();
        let (files, db) = (t.path().join("pliki"), t.path().join("baza"));
        write(t.path(), &Pointer { data_dir: Some(files.clone()), db_dir: None }).unwrap();
        assert_eq!(dirs(t.path()), (files.clone(), files.clone()));
        write(t.path(), &Pointer { data_dir: Some(files.clone()), db_dir: Some(db.clone()) }).unwrap();
        assert_eq!(dirs(t.path()), (files, db.clone()));
        // only the database moved: the files stay in the default directory
        write(t.path(), &Pointer { data_dir: None, db_dir: Some(db.clone()) }).unwrap();
        assert_eq!(dirs(t.path()), (t.path().to_path_buf(), db));
    }

    #[test]
    fn the_old_single_key_file_still_reads() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join(POINTER_FILE), r#"{"data_dir":"D:\\Nosse\\Dane"}"#).unwrap();
        let (d, b) = dirs(t.path());
        assert_eq!((d.clone(), b), (PathBuf::from("D:\\Nosse\\Dane"), d));
    }

    #[test]
    fn a_missing_database_is_not_a_first_start() {
        let t = tempfile::tempdir().unwrap();
        let (app, db) = (t.path().join("app"), t.path().join("baza"));
        std::fs::create_dir_all(&app).unwrap();
        assert_eq!(missing_database(&app), None); // nothing yet: the database will be created
        write(&app, &Pointer { data_dir: None, db_dir: Some(db.clone()) }).unwrap();
        assert_eq!(missing_database(&app), Some(db.join(DB_FILE))); // the configured folder is gone
        std::fs::create_dir_all(&db).unwrap();
        assert_eq!(missing_database(&app), None); // a chosen, still empty folder
        std::fs::write(db.join(DB_FILE), b"x").unwrap();
        mark_database(&app);
        assert_eq!(missing_database(&app), None);
        std::fs::remove_file(db.join(DB_FILE)).unwrap();
        assert_eq!(missing_database(&app), Some(db.join(DB_FILE)));
        // also when the pointer itself got lost
        write(&app, &Pointer::default()).unwrap();
        assert!(missing_database(&app).is_some() && !crate::firstrun::is_fresh(&app));
        forget_database(&app).unwrap();
        forget_database(&app).unwrap();
        assert_eq!(missing_database(&app), None);
    }

    #[test]
    fn an_empty_pointer_removes_the_file() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), &Pointer { data_dir: Some(t.path().join("x")), db_dir: None }).unwrap();
        assert!(t.path().join(POINTER_FILE).is_file());
        write(t.path(), &Pointer::default()).unwrap();
        assert!(!t.path().join(POINTER_FILE).exists());
        write(t.path(), &Pointer::default()).unwrap(); // a repeat without an error
    }
}
