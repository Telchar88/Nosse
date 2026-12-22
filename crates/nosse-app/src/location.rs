// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The data location (person folders, and the database with its settings and backups): a pointer in a fixed application directory and copying to a new place.
//!
//! The `location.json` file ALWAYS lies in the default directory (`%APPDATA%\pl.nosse.app`), because only there does the program know
//! where to look. The person folders lie in the data directory; the database, `settings.json` and backups lie in the database directory
//! (the same one unless set separately, so that e.g. the files can sit in a cloud-synced folder and the database cannot).
//! Paths in the database are relative, so moving the data directory changes nothing in the database.

use nosse_core::AppError;
use std::path::{Path, PathBuf};

use nosse_db::pointer;
pub const DB_FILE: &str = "genea.sqlite";

/// Entries of the data directory that we do NOT copy to the new place (the database is copied separately with a consistent write).
fn skipped(name: &str) -> bool {
    let n = name.to_lowercase();
    n == "cache" || n == "location.json" || n == pointer::MARK_FILE || n.starts_with(DB_FILE) || n == "settings.json.tmp"
}

/// Chooses the directories from `location.json`: the person folders and the database folder (by default the same one).
/// A directory that cannot be used (a drive that is gone?) falls back to the default one, with a warning.
pub fn resolve_dirs(default_dir: &Path) -> (PathBuf, PathBuf, Option<String>) {
    let p = pointer::read(default_dir);
    let mut warnings = Vec::new();
    let mut usable = |wanted: Option<PathBuf>, what: &str, fallback: &Path| -> PathBuf {
        match wanted {
            None => fallback.to_path_buf(),
            Some(dir) if std::fs::create_dir_all(&dir).is_ok() && dir.is_dir() => dir,
            Some(dir) => {
                warnings.push(format!(
                    "Nie można użyć folderu {what} „{}” (dysk niedostępny?). Użyto: {}.",
                    dir.display(),
                    fallback.display()
                ));
                fallback.to_path_buf()
            }
        }
    };
    let data_dir = usable(p.data_dir, "danych", default_dir);
    // without a separate database folder the database stays with the files
    let db_dir = usable(p.db_dir, "bazy", &data_dir);
    (data_dir, db_dir, if warnings.is_empty() { None } else { Some(warnings.join(" ")) })
}

/// Saves the pointer; `None` for both removes it (back to the default directory).
pub fn write_pointer(default_dir: &Path, data_dir: Option<&Path>, db_dir: Option<&Path>) -> std::io::Result<()> {
    pointer::write(default_dir, &pointer::Pointer { data_dir: data_dir.map(Path::to_path_buf), db_dir: db_dir.map(Path::to_path_buf) })
}

/// Whether `inner` lies inside `outer` (after canonicalization, if possible).
fn is_inside(inner: &Path, outer: &Path) -> bool {
    canon(inner).starts_with(canon(outer))
}

/// Canonicalization also for a path that does not exist yet: we canonicalize the nearest existing parent directory
/// and append the rest (without this, on Windows, `\\?\C:\x` and `C:\x\nowy` could not be compared).
fn canon(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut cur = p;
    loop {
        if let Ok(c) = cur.canonicalize() {
            return rest.iter().rev().fold(c, |acc, part: &&std::ffi::OsStr| acc.join(part));
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name);
                cur = parent;
            }
            _ => return p.to_path_buf(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct CopyReport {
    pub files: usize,
    pub bytes: u64,
}

/// Copies the contents of the data directory (without the database, `cache` and the pointer) to `dst` and checks the sizes of the copied files.
/// The caller copies the database (a consistent copy via `VACUUM INTO`). Deletes nothing in the source.
pub fn copy_data_tree(src: &Path, dst: &Path) -> Result<CopyReport, AppError> {
    if is_inside(dst, src) {
        return Err(AppError::code("loc.insideCurrent"));
    }
    std::fs::create_dir_all(dst).map_err(|e| format!("Nie można utworzyć folderu „{}”: {e}", dst.display()))?;
    let mut report = CopyReport { files: 0, bytes: 0 };
    copy_dir(src, dst, &mut report, true)?;
    Ok(report)
}

fn copy_dir(src: &Path, dst: &Path, report: &mut CopyReport, top: bool) -> Result<(), AppError> {
    for e in std::fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if top && skipped(&name) {
            continue;
        }
        let (from, to) = (e.path(), dst.join(&name));
        let ty = e.file_type().map_err(|e| e.to_string())?;
        if ty.is_dir() {
            std::fs::create_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
            copy_dir(&from, &to, report, false)?;
        } else if ty.is_file() {
            let n = std::fs::copy(&from, &to).map_err(|e| format!("Kopiowanie {}: {e}", from.display()))?;
            let got = std::fs::metadata(&to).map(|m| m.len()).unwrap_or(0);
            if got != n || got != e.metadata().map(|m| m.len()).unwrap_or(got) {
                return Err(AppError::code("loc.sizeMismatch").with("path", to.display()));
            }
            report.files += 1;
            report.bytes += n;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nosse_db::pointer::POINTER_FILE;

    #[test]
    fn domyslny_katalog_gdy_brak_wskaznika() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(resolve_dirs(d.path()), (d.path().to_path_buf(), d.path().to_path_buf(), None));
    }

    #[test]
    fn wskaznik_zapis_odczyt_i_usuniecie() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("inne_miejsce");
        write_pointer(d.path(), Some(&target), None).unwrap();
        let (files, db, warn) = resolve_dirs(d.path());
        assert_eq!((files.as_path(), db.as_path(), warn), (target.as_path(), target.as_path(), None));
        assert!(target.is_dir());
        write_pointer(d.path(), None, None).unwrap();
        write_pointer(d.path(), None, None).unwrap(); // a repeat without an error
        assert_eq!(resolve_dirs(d.path()).0, d.path());
    }

    #[test]
    fn baza_i_pliki_moga_lezec_osobno() {
        let d = tempfile::tempdir().unwrap();
        let (files, db) = (d.path().join("dokumenty").join("Nosse"), d.path().join("c").join("Nosse").join("konto"));
        write_pointer(d.path(), Some(&files), Some(&db)).unwrap();
        let (f, b, warn) = resolve_dirs(d.path());
        assert_eq!((f.as_path(), b.as_path(), warn), (files.as_path(), db.as_path(), None));
        assert!(files.is_dir() && db.is_dir());
    }

    #[test]
    fn niedostepny_folder_daje_domyslny_z_ostrzezeniem() {
        let d = tempfile::tempdir().unwrap();
        let blocker = d.path().join("plik");
        std::fs::write(&blocker, b"x").unwrap();
        write_pointer(d.path(), Some(&blocker.join("podfolder")), None).unwrap(); // a "folder" inside a regular file
        let (dir, db, warn) = resolve_dirs(d.path());
        assert_eq!((dir.as_path(), db.as_path()), (d.path(), d.path()));
        assert!(warn.unwrap().contains("Nie można użyć"));
        // an unusable database folder falls back to the files folder, not to the default one
        let files = d.path().join("pliki");
        write_pointer(d.path(), Some(&files), Some(&blocker.join("baza"))).unwrap();
        let (dir, db, warn) = resolve_dirs(d.path());
        assert_eq!((dir.as_path(), db.as_path()), (files.as_path(), files.as_path()));
        assert!(warn.unwrap().contains("bazy"));
    }

    #[test]
    fn kopiowanie_pomija_baze_cache_i_wskaznik_a_zrodlo_zostaje() {
        let s = tempfile::tempdir().unwrap();
        let t = tempfile::tempdir().unwrap();
        let (src, dst) = (s.path(), t.path().join("nowy"));
        std::fs::create_dir_all(src.join("Drzewo/Kowalski/Kowalski_Jan_1890/dokumenty")).unwrap();
        std::fs::write(src.join("Drzewo/Kowalski/Kowalski_Jan_1890/dokumenty/akt.jpg"), b"JPEG").unwrap();
        std::fs::write(src.join("settings.json"), b"{}").unwrap();
        std::fs::write(src.join(DB_FILE), b"db").unwrap();
        std::fs::write(src.join("genea.sqlite-wal"), b"w").unwrap();
        std::fs::create_dir_all(src.join("cache/tiles")).unwrap();
        std::fs::write(src.join("cache/tiles/1.png"), b"p").unwrap();
        std::fs::write(src.join(POINTER_FILE), b"{}").unwrap();
        let r = copy_data_tree(src, &dst).unwrap();
        assert_eq!(r, CopyReport { files: 2, bytes: 6 });
        assert!(dst.join("Drzewo/Kowalski/Kowalski_Jan_1890/dokumenty/akt.jpg").is_file());
        assert!(dst.join("settings.json").is_file());
        assert!(!dst.join(DB_FILE).exists() && !dst.join("cache").exists() && !dst.join(POINTER_FILE).exists());
        assert!(src.join(DB_FILE).is_file() && src.join("Drzewo").is_dir()); // the source untouched
    }

    #[test]
    fn nie_kopiuje_do_srodka_wlasnego_katalogu() {
        let s = tempfile::tempdir().unwrap();
        assert!(copy_data_tree(s.path(), &s.path().join("wewnatrz")).is_err());
    }
}
