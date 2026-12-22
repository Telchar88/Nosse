// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! A person's folder on disk: one folder = one person. People with the same surname, first name and year get numbered
//! folders (`Nowak_Jan_1900`, `Nowak_Jan_1900_2`). Moving a folder takes along every path in the database that points into it.

use std::fs;
use std::path::Path;

use nosse_core::folders;
use uuid::Uuid;

use crate::repo::{Db, DbError, Result};

fn bad(msg: impl Into<String>) -> DbError {
    DbError::Invalid(msg.into())
}

/// The part of `path` after `folder/` (regardless of letter case, like the Windows file system); `None` when it lies elsewhere.
fn inside<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let end = path.char_indices().nth(folder.chars().count())?.0;
    let rest = path[end..].strip_prefix('/')?;
    (path[..end].to_lowercase() == folder.to_lowercase()).then_some(rest)
}

/// The path after the folder `old` became `new`: relative to the data directory or a full one leading into it.
fn moved_path(path: &str, old: &str, new: &str, data_dir: &str) -> Option<String> {
    let p = path.replace('\\', "/");
    if let Some(rest) = inside(&p, old) {
        return Some(format!("{new}/{rest}"));
    }
    // a full path becomes a relative one: it survives moving the data directory
    inside(inside(&p, data_dir)?, old).map(|rest| format!("{new}/{rest}"))
}

impl Db {
    /// Whether the folder belongs to anyone other than `person_id` (in any tree).
    pub fn folder_used_by_others(&self, folder: &str, person_id: Uuid) -> Result<bool> {
        // letter case is compared here, because SQLite's lower() knows only ASCII
        let mut st = self.conn.prepare_cached(
            "SELECT folder_path FROM tree_persons WHERE deleted_at IS NULL AND person_id <> ?1 AND length(folder_path) = ?2",
        )?;
        let wanted = folder.to_lowercase();
        let rows = st.query_map(rusqlite::params![person_id.to_string(), folder.chars().count() as i64], |r| r.get::<_, String>(0))?;
        for f in rows {
            if f?.to_lowercase() == wanted {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `base`, or its first numbered variant that no other person uses.
    pub fn free_person_folder(&self, base: &str, person_id: Uuid) -> Result<String> {
        for n in 1..=folders::MAX_FOLDER_NUMBER {
            let candidate = folders::numbered_folder(base, n);
            if !self.folder_used_by_others(&candidate, person_id)? {
                return Ok(candidate);
            }
        }
        Err(bad(format!("Zbyt wiele osób o tych samych danych: {base}")))
    }

    /// Creates a folder of the person's OWN (with subfolders); returns the path for the database.
    pub fn create_person_folder(
        &self,
        data_dir: &Path,
        tree_folder: &str,
        first_name: &str,
        last_name: &str,
        birth_year: Option<i32>,
        person_id: Uuid,
    ) -> Result<String> {
        let rel = Path::new(&folders::sanitize(tree_folder)).join(folders::person_relative_path(first_name, last_name, birth_year));
        let rel = self.free_person_folder(&folders::to_db_path(&rel), person_id)?;
        folders::create_subfolders(&data_dir.join(&rel)).map_err(|e| bad(format!("Nie można utworzyć folderu osoby: {e}")))?;
        Ok(rel)
    }

    /// Renames a person's folder on disk and in the database: files (also other people's records pointing into it) and sources.
    /// When the database refuses, the folder goes back under its old name.
    pub fn move_person_folder(&self, data_dir: &Path, tree_id: Uuid, person_id: Uuid, old: &str, new: &str) -> Result<()> {
        if self.folder_used_by_others(old, person_id)? {
            return Err(bad("Ten folder jest wspólny dla kilku osób, więc zostaje pod dotychczasową nazwą."));
        }
        let (from, to) = (data_dir.join(old), data_dir.join(new));
        let on_disk = from.exists();
        if on_disk {
            rename_folder(&from, &to, old.to_lowercase() == new.to_lowercase())
                .map_err(|e| bad(format!("Nie można zmienić nazwy folderu: {e}")))?;
        }
        let written = self.with_transaction(|db| {
            db.set_folder_path(tree_id, person_id, new)?;
            db.repoint_files(data_dir, |p, dir| moved_path(p, old, new, dir))
        });
        if written.is_err() && on_disk {
            let _ = rename_folder(&to, &from, old.to_lowercase() == new.to_lowercase());
        }
        written
    }

    /// After a single file was moved: sources pointing at it follow.
    pub(crate) fn repoint_sources_of_file(&self, data_dir: &Path, old: &str, new: &str) -> Result<()> {
        let same = |p: &str| p.to_lowercase() == old.to_lowercase();
        self.repoint_table("sources", data_dir, &|p, dir| {
            let p = p.replace('\\', "/");
            (same(&p) || inside(&p, dir).is_some_and(same)).then(|| new.to_string())
        })
    }

    fn repoint_files(&self, data_dir: &Path, map: impl Fn(&str, &str) -> Option<String>) -> Result<()> {
        self.repoint_table("media_files", data_dir, &map)?;
        self.repoint_table("sources", data_dir, &map)
    }

    fn repoint_table(&self, table: &str, data_dir: &Path, map: &dyn Fn(&str, &str) -> Option<String>) -> Result<()> {
        let dir = data_dir.to_string_lossy().replace('\\', "/");
        let dir = dir.trim_end_matches('/');
        for mut row in self.raw_rows(table)? {
            if row.deleted_at.is_some() {
                continue;
            }
            let Some(path) = row.fields.get("file_path").cloned().flatten() else { continue };
            if let Some(new) = map(&path, dir) {
                row.fields.insert("file_path".into(), Some(new));
                self.raw_upsert(table, &row)?;
            }
        }
        Ok(())
    }
}

fn rename_folder(from: &Path, to: &Path, case_only: bool) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if !case_only {
        return fs::rename(from, to);
    }
    // a mere change of letter case (Windows: the "same" folder) — through a temporary name
    let tmp = from.with_file_name(format!("{}.zmiana_nazwy", from.file_name().unwrap_or_default().to_string_lossy()));
    fs::rename(from, &tmp)?;
    fs::rename(&tmp, to).inspect_err(|_| {
        let _ = fs::rename(&tmp, from);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sciezka_po_przeniesieniu_folderu() {
        let m = |p: &str| moved_path(p, "T/Łoś/Łoś_Jan", "T/Łoś/Łoś_Jan_1900", "D:/dane");
        assert_eq!(m("T/Łoś/Łoś_Jan/dokumenty/a.jpg").as_deref(), Some("T/Łoś/Łoś_Jan_1900/dokumenty/a.jpg"));
        assert_eq!(m("t\\łoś\\łoś_jan\\inne\\Ż.pdf").as_deref(), Some("T/Łoś/Łoś_Jan_1900/inne/Ż.pdf"));
        assert_eq!(m("D:\\dane\\T\\Łoś\\Łoś_Jan\\a.jpg").as_deref(), Some("T/Łoś/Łoś_Jan_1900/a.jpg"));
        // a longer name, another place and the folder itself stay
        assert_eq!(m("T/Łoś/Łoś_Jan_2/a.jpg"), None);
        assert_eq!(m("E:/skany/T/Łoś/Łoś_Jan/a.jpg"), None);
        assert_eq!(m("T/Łoś/Łoś_Jan"), None);
        assert_eq!(m(""), None);
    }
}
