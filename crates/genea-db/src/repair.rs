// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Repairs of single items of the "files and folders check".
//! Each repair works on ONE item, re-checks the state (the list may have gone stale) and deletes nothing
//! needlessly: a file shared with another person is copied, not moved; a folder occupied by another person
//! (or an existing target) results in a refusal with an explanation. Not repairable: a file missing on disk, a file without a record.

use std::fs;
use std::path::{Component, Path};

use genea_core::folders;
use uuid::Uuid;

use crate::rawsync::RawRow;
use crate::repo::{Db, DbError, Result};

fn bad(msg: impl Into<String>) -> DbError {
    DbError::Invalid(msg.into())
}

fn safe(rel: &str) -> Result<()> {
    let ok = !rel.is_empty() && !rel.contains('\\') && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)));
    if ok {
        Ok(())
    } else {
        Err(bad(format!("Niebezpieczna ścieżka: „{rel}”.")))
    }
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to)?;
    fs::remove_file(from)
}

impl Db {
    /// A person's folder in a given tree (`tree_persons.folder_path`).
    fn person_folder_in(&self, tree_id: Uuid, person_id: Uuid) -> Result<String> {
        Ok(self
            .conn
            .query_row(
                "SELECT folder_path FROM tree_persons WHERE tree_id = ?1 AND person_id = ?2 AND deleted_at IS NULL",
                [tree_id.to_string(), person_id.to_string()],
                |r| r.get::<_, String>(0),
            )
            .unwrap_or_default())
    }

    /// Performs the repair of one check item; returns a description of what was done.
    pub fn repair_file_issue(&self, tree_id: Uuid, person_id: Uuid, code: &str, args: &[String], data_dir: &Path) -> Result<String> {
        match code {
            "folder_missing" => self.repair_folder_missing(tree_id, person_id, data_dir),
            "file_outside_folder" => self.repair_file_outside(tree_id, person_id, args.first().map(String::as_str).unwrap_or(""), data_dir),
            "folder_name_stale" => self.repair_folder_stale(tree_id, person_id, data_dir),
            _ => Err(bad("Tego problemu nie da się naprawić automatycznie.")),
        }
    }

    fn repair_folder_missing(&self, tree_id: Uuid, person_id: Uuid, data_dir: &Path) -> Result<String> {
        let folder = self.person_folder_in(tree_id, person_id)?;
        safe(&folder)?;
        let base = data_dir.join(&folder);
        if base.is_dir() {
            return Err(bad("Folder już istnieje — odśwież kontrolę."));
        }
        for sub in folders::SUBFOLDERS {
            fs::create_dir_all(base.join(sub)).map_err(|e| bad(format!("Nie można utworzyć folderu: {e}")))?;
        }
        Ok(format!("Utworzono folder {folder}"))
    }

    fn repair_file_outside(&self, tree_id: Uuid, person_id: Uuid, path: &str, data_dir: &Path) -> Result<String> {
        safe(path)?;
        let folder = self.person_folder_in(tree_id, person_id)?;
        if folder.is_empty() {
            return Err(bad("Osoba nie ma folderu w tym drzewie."));
        }
        safe(&folder)?;
        let rows: Vec<RawRow> = self
            .raw_rows("media_files")?
            .into_iter()
            .filter(|r| {
                r.deleted_at.is_none()
                    && r.fields["person_id"].as_deref() == Some(&person_id.to_string())
                    && r.fields["file_path"].as_deref() == Some(path)
            })
            .collect();
        let Some(mut row) = rows.into_iter().next() else { return Err(bad("Rekord pliku już nie istnieje — odśwież kontrolę.")) };
        if path.to_lowercase().starts_with(&format!("{}/", folder.to_lowercase())) {
            return Err(bad("Plik już leży w folderze osoby — odśwież kontrolę."));
        }
        let src = data_dir.join(path);
        if !src.is_file() {
            return Err(bad("Pliku nie ma na dysku — tego nie da się naprawić."));
        }
        let file_name = Path::new(path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let parent_name =
            Path::new(path).parent().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let sub = match folders::SUBFOLDERS.iter().find(|s| **s == parent_name) {
            Some(s) => *s,
            None => match row.fields["kind"].as_deref() {
                Some("Photo") => "zdjecia",
                Some("Document") => "dokumenty",
                _ => "inne",
            },
        };
        let new_rel = format!("{folder}/{sub}/{file_name}");
        let dest = data_dir.join(&new_rel);
        if dest.exists() {
            return Err(bad(format!("W folderze osoby jest już plik o tej nazwie: {new_rel}")));
        }
        fs::create_dir_all(dest.parent().unwrap()).map_err(|e| bad(format!("Nie można utworzyć folderu: {e}")))?;
        let shared: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM media_files WHERE file_path = ?1 AND person_id <> ?2 AND deleted_at IS NULL)",
            [path, &person_id.to_string()],
            |r| r.get(0),
        )?;
        if shared {
            fs::copy(&src, &dest).map_err(|e| bad(format!("Nie można skopiować pliku: {e}")))?;
        } else {
            move_file(&src, &dest).map_err(|e| bad(format!("Nie można przenieść pliku: {e}")))?;
        }
        row.fields.insert("file_path".into(), Some(new_rel.clone()));
        if let Err(e) = self.raw_upsert("media_files", &row) {
            // the database did not accept the new path — the file goes back so the record does not point at nothing
            if shared {
                let _ = fs::remove_file(&dest);
            } else {
                let _ = move_file(&dest, &src);
            }
            return Err(e);
        }
        Ok(format!("{} {new_rel}", if shared { "Skopiowano (plik używa też inna osoba) do" } else { "Przeniesiono do" }))
    }

    fn repair_folder_stale(&self, tree_id: Uuid, person_id: Uuid, data_dir: &Path) -> Result<String> {
        let old = self.person_folder_in(tree_id, person_id)?;
        safe(&old)?;
        let (first, last, year): (String, String, Option<i32>) = self.conn.query_row(
            "SELECT first_name, last_name, birth_year FROM persons WHERE id = ?1 AND deleted_at IS NULL",
            [person_id.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let tree_folder = self.list_trees()?.into_iter().find(|t| t.id == tree_id).map(|t| t.folder).unwrap_or_default();
        let new = format!("{}/{}", tree_folder, folders::to_db_path(&folders::person_relative_path(&first, &last, year)));
        safe(&new)?;
        if old == new {
            return Err(bad("Nazwa folderu jest już aktualna — odśwież kontrolę."));
        }
        let sharing: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM tree_persons WHERE lower(folder_path) = lower(?1) AND deleted_at IS NULL",
            [&old],
            |r| r.get(0),
        )?;
        if sharing > 1 {
            return Err(bad("Ten folder jest wspólny dla kilku osób o identycznych danych — zmiana nazwy zmieszałaby ich dokumenty."));
        }
        let (src, dest) = (data_dir.join(&old), data_dir.join(&new));
        if !src.is_dir() {
            return Err(bad("Folder osoby nie istnieje — najpierw utwórz brakujący folder."));
        }
        let case_only = old.to_lowercase() == new.to_lowercase();
        if dest.exists() && !case_only {
            return Err(bad(format!("Folder docelowy już istnieje (zajęty przez inną osobę?): {new}")));
        }
        fs::create_dir_all(dest.parent().unwrap()).map_err(|e| bad(format!("Nie można utworzyć folderu: {e}")))?;
        fs::rename(&src, &dest).map_err(|e| bad(format!("Nie można zmienić nazwy folderu: {e}")))?;
        // the database: the person's folder and the paths of their files (on error we go back to the old name)
        let db_part = self.with_transaction(|db| {
            db.set_folder_path(tree_id, person_id, &new)?;
            let prefix = format!("{}/", old.to_lowercase());
            for mut row in db.raw_rows("media_files")? {
                if row.deleted_at.is_some() || row.fields["person_id"].as_deref() != Some(&person_id.to_string()) {
                    continue;
                }
                let p = row.fields["file_path"].clone().unwrap_or_default();
                if p.to_lowercase().starts_with(&prefix) {
                    row.fields.insert("file_path".into(), Some(format!("{new}/{}", &p[prefix.len()..])));
                    db.raw_upsert("media_files", &row)?;
                }
            }
            Ok(())
        });
        if let Err(e) = db_part {
            let _ = fs::rename(&dest, &src);
            return Err(e);
        }
        Ok(format!("Zmieniono nazwę folderu: {old} → {new}"))
    }
}
