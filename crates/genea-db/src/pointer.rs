// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The location pointer `location.json` in the fixed per-account application directory (`%APPDATA%\pl.genea.app`).
//!
//! Two directories can be configured independently:
//! - `data_dir` — the person folders with photos, scans and documents (database paths are relative to it);
//! - `db_dir` — the database, `settings.json` and the default backup folder.
//!
//! Without `db_dir` the database lives in `data_dir`, as in installations that predate the split. The file lies in a per-account
//! directory, so every Windows account has its own pointer, its own database and its own files — nothing is shared between accounts.
//! Shared by Genea and Genea Foto, so both always agree on where the data is.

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
        std::fs::write(t.path().join(POINTER_FILE), r#"{"data_dir":"D:\\Genea\\Dane"}"#).unwrap();
        let (d, b) = dirs(t.path());
        assert_eq!((d.clone(), b), (PathBuf::from("D:\\Genea\\Dane"), d));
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
