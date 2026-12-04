// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The move from the program's former name (Genea, application directories `pl.genea.app` / `pl.genea.foto`) to Nosse
//! (`pl.nosse.app` / `pl.nosse.foto`).
//!
//! PRIORITY: data. The default application directory can ALSO be the data directory (database, backups, person folders),
//! so it is moved WHOLE with one rename, never copied file by file. If the rename fails (a file open in another program,
//! a different volume, missing rights), nothing is touched and the program keeps working in the old directory; the next
//! start tries again. The pointer `location.json` and the backup folder in `settings.json` are rewritten only when they
//! point INSIDE the moved directory.

use std::path::{Path, PathBuf};

/// The application directory of the main program before the rename.
pub const OLD_APP_ID: &str = "pl.genea.app";
/// The application directory of the photo program before the rename.
pub const OLD_FOTO_ID: &str = "pl.genea.foto";

/// The directory to use for `new_dir` (`<parent>/<new id>`) whose former name was `<parent>/<old_id>`.
/// Moves the old one once; returns the new directory, or the old one when it still exists and the move did not happen.
pub fn adopt(new_dir: &Path, old_id: &str) -> PathBuf {
    let Some(parent) = new_dir.parent() else { return new_dir.to_path_buf() };
    let old_dir = parent.join(old_id);
    if new_dir.exists() || !old_dir.is_dir() {
        return new_dir.to_path_buf();
    }
    match std::fs::rename(&old_dir, new_dir) {
        Ok(()) => {
            rewrite_paths(new_dir, &old_dir);
            new_dir.to_path_buf()
        }
        Err(_) => old_dir,
    }
}

/// Moves an old directory that holds nothing but program state (e.g. the WebView2 profile). Errors are ignored:
/// the worst case is a lost language/theme choice.
pub fn adopt_quietly(new_dir: &Path, old_id: &str) {
    let _ = adopt(new_dir, old_id);
}

/// Run at the very start of `main`, BEFORE the window exists (the window's WebView2 profile lives in the local application
/// directory and is locked as soon as the window is created). Moves `<base>/<old_id>` → `<base>/<new_id>` for every base
/// directory where the operating system keeps per-account application directories. Errors are left for [`adopt`]
/// to handle later (it falls back to the old directory).
pub fn adopt_early(new_id: &str, old_id: &str) {
    for base in app_bases() {
        let _ = adopt(&base.join(new_id), old_id);
    }
}

/// The per-account directories that hold application directories (the same ones Tauri uses for `app_data_dir`
/// and `app_local_data_dir`).
fn app_bases() -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut v = Vec::new();
    if cfg!(windows) {
        v.extend(env("APPDATA"));
        v.extend(env("LOCALAPPDATA"));
    } else if cfg!(target_os = "macos") {
        v.extend(env("HOME").map(|h| h.join("Library").join("Application Support")));
    } else {
        v.extend(env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local").join("share"))));
    }
    v.dedup();
    v
}

/// `p` moved together with the directory: `<old>/x` → `<new>/x`; other paths unchanged.
fn moved(p: &str, old_dir: &Path, new_dir: &Path) -> Option<String> {
    let rest = Path::new(p).strip_prefix(old_dir).ok()?;
    Some(new_dir.join(rest).display().to_string())
}

fn rewrite_paths(new_dir: &Path, old_dir: &Path) {
    // location.json: data_dir / db_dir
    let ptr = new_dir.join(crate::pointer::POINTER_FILE);
    if let Some(mut v) = read_json(&ptr) {
        let mut changed = false;
        for key in ["data_dir", "db_dir"] {
            if let Some(n) = v[key].as_str().and_then(|s| moved(s, old_dir, new_dir)) {
                v[key] = n.into();
                changed = true;
            }
        }
        if changed {
            write_json(&ptr, &v);
        }
    }
    // settings.json: backup.folder (lies in the database directory — the moved one, or the one the pointer names)
    let db_dir = crate::pointer::dirs(new_dir).1;
    let settings = db_dir.join("settings.json");
    if let Some(mut v) = read_json(&settings) {
        if let Some(n) = v["backup"]["folder"].as_str().and_then(|s| moved(s, old_dir, new_dir)) {
            v["backup"]["folder"] = n.into();
            write_json(&settings, &v);
        }
    }
}

fn read_json(p: &Path) -> Option<serde_json::Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

fn write_json(p: &Path, v: &serde_json::Value) {
    if let Ok(t) = serde_json::to_string_pretty(v) {
        let _ = std::fs::write(p, t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn przenosi_caly_katalog_i_poprawia_wskazniki() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join(OLD_APP_ID);
        std::fs::create_dir_all(old.join("kopie")).unwrap();
        std::fs::create_dir_all(old.join("Rodzina Wróblewskich")).unwrap();
        std::fs::write(old.join("genea.sqlite"), b"baza").unwrap();
        let data = old.join("dane");
        std::fs::write(
            old.join("location.json"),
            serde_json::json!({ "data_dir": data.display().to_string(), "db_dir": "D:\\Gdzie\\Indziej" }).to_string(),
        )
        .unwrap();
        // settings.json in the db directory named by the pointer is outside — leave it; one in the moved dir is checked below
        let new = t.path().join("pl.nosse.app");
        assert_eq!(adopt(&new, OLD_APP_ID), new);
        assert!(!old.exists());
        assert_eq!(std::fs::read(new.join("genea.sqlite")).unwrap(), b"baza");
        assert!(new.join("Rodzina Wróblewskich").is_dir());
        let v = read_json(&new.join("location.json")).unwrap();
        assert_eq!(v["data_dir"].as_str().unwrap(), new.join("dane").display().to_string());
        assert_eq!(v["db_dir"].as_str().unwrap(), "D:\\Gdzie\\Indziej", "ścieżka spoza katalogu bez zmian");
        // the second call does nothing
        assert_eq!(adopt(&new, OLD_APP_ID), new);
    }

    #[test]
    fn poprawia_folder_kopii_w_przeniesionym_katalogu() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join(OLD_APP_ID);
        std::fs::create_dir_all(&old).unwrap();
        let backups = old.join("moje kopie");
        std::fs::write(
            old.join("settings.json"),
            serde_json::json!({ "backup": { "enabled": true, "folder": backups.display().to_string() }, "inne": 1 }).to_string(),
        )
        .unwrap();
        let new = t.path().join("pl.nosse.app");
        adopt(&new, OLD_APP_ID);
        let v = read_json(&new.join("settings.json")).unwrap();
        assert_eq!(v["backup"]["folder"].as_str().unwrap(), new.join("moje kopie").display().to_string());
        assert_eq!(v["inne"], 1);
    }

    #[test]
    fn nowy_juz_jest_albo_starego_brak() {
        let t = tempfile::tempdir().unwrap();
        let new = t.path().join("pl.nosse.app");
        assert_eq!(adopt(&new, OLD_APP_ID), new, "brak obu: nowy");
        std::fs::create_dir_all(&new).unwrap();
        std::fs::create_dir_all(t.path().join(OLD_APP_ID)).unwrap();
        assert_eq!(adopt(&new, OLD_APP_ID), new, "nowy istnieje: stary nietknięty");
        assert!(t.path().join(OLD_APP_ID).exists());
    }

    #[cfg(windows)]
    #[test]
    fn otwarty_plik_blokuje_przeniesienie_i_zostaje_stary() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join(OLD_APP_ID);
        std::fs::create_dir_all(&old).unwrap();
        // an open file without FILE_SHARE_DELETE blocks renaming its directory on Windows
        use std::os::windows::fs::OpenOptionsExt;
        let _f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(old.join("genea.sqlite")).unwrap();
        let new = t.path().join("pl.nosse.app");
        assert_eq!(adopt(&new, OLD_APP_ID), old);
        assert!(!new.exists());
    }
}
