// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The first start on an account: the default places for the data.
//!
//! - the database (with settings and backups) goes to `<system drive>\Nosse\<account>` — a short, local path that is not
//!   synchronized by a cloud client (a SQLite file being written while a sync client reads it can get corrupted);
//! - the person folders (photos, scans, documents) go to `Documents\Nosse` of the account — ordinary files, fine to sync.
//!
//! Every Windows account gets its own pair, and nothing is shared between accounts. The database folder is restricted so that
//! only the account (and SYSTEM and administrators — Windows cannot exclude those) can read it.
//! An installation that already has a pointer or a database in the application directory is never touched.

use std::path::{Path, PathBuf};

use crate::pointer::{self, Pointer, POINTER_FILE};

/// Name of the top-level folder, both on the system drive and in Documents.
pub const FOLDER_NAME: &str = "Nosse";
const DB_FILE: &str = "genea.sqlite";

/// What the first start decided; shown to the user in a welcome window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstRun {
    pub data_dir: PathBuf,
    pub db_dir: PathBuf,
    /// The database folder is restricted to the account (otherwise the user should be told to protect it).
    pub restricted: bool,
    /// The system drive could not be used, so the database sits in the application directory.
    pub db_fallback: bool,
}

/// A fresh installation: no pointer, no database in the application directory and no trace of an earlier one.
pub fn is_fresh(default_dir: &Path) -> bool {
    [POINTER_FILE, pointer::MARK_FILE, DB_FILE].iter().all(|f| !default_dir.join(f).exists())
}

/// `<system drive>\Nosse` (`C:\Nosse`); on other systems a folder in the home directory.
pub fn system_db_root() -> PathBuf {
    match std::env::var_os("SystemDrive") {
        Some(d) if !d.is_empty() => PathBuf::from(format!("{}\\{FOLDER_NAME}", d.to_string_lossy())),
        _ => std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(format!(".{}", FOLDER_NAME.to_lowercase())))
            .unwrap_or_else(|| PathBuf::from(FOLDER_NAME)),
    }
}

/// The account name for the per-account folder (safe as a path segment).
pub fn current_user() -> String {
    let raw = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let clean = nosse_core::folders::sanitize(&raw);
    if clean.is_empty() {
        "uzytkownik".to_string()
    } else {
        clean
    }
}

/// The first start with the places taken from the environment.
pub fn apply_defaults(default_dir: &Path, documents_dir: &Path) -> Option<FirstRun> {
    apply(default_dir, documents_dir, &system_db_root(), &current_user())
}

/// Chooses the places for a fresh installation, creates them, protects the database folder and writes the pointer.
/// Returns `None` when this is not a fresh installation.
pub fn apply(default_dir: &Path, documents_dir: &Path, db_root: &Path, user: &str) -> Option<FirstRun> {
    if !is_fresh(default_dir) {
        return None;
    }
    let wanted_files = documents_dir.join(FOLDER_NAME);
    let data_dir = if std::fs::create_dir_all(&wanted_files).is_ok() { wanted_files } else { default_dir.to_path_buf() };

    let wanted_db = db_root.join(user);
    let (db_dir, db_fallback) = match std::fs::create_dir_all(&wanted_db) {
        Ok(()) => (wanted_db, false),
        // the system drive is not writable for this account: the application directory is per account, local and not synchronized
        Err(_) => (default_dir.to_path_buf(), true),
    };
    let restricted = !db_fallback && restrict_to_owner(&db_dir).is_ok();

    let written = pointer::write(default_dir, &Pointer { data_dir: Some(data_dir.clone()), db_dir: Some(db_dir.clone()) });
    written.ok()?;
    Some(FirstRun { data_dir, db_dir, restricted, db_fallback })
}

/// Removes inherited permissions and leaves access to the current account, SYSTEM and administrators.
#[cfg(windows)]
fn restrict_to_owner(dir: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    let name = std::env::var("USERNAME").unwrap_or_default();
    if name.is_empty() {
        return Err(std::io::Error::other("unknown account name"));
    }
    let account = if domain.is_empty() { name } else { format!("{domain}\\{name}") };
    let status = std::process::Command::new("icacls")
        .arg(dir)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("{account}:(OI)(CI)F"))
        .args(["/grant:r", "*S-1-5-18:(OI)(CI)F", "/grant:r", "*S-1-5-32-544:(OI)(CI)F"])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()?
        .status;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("icacls failed"))
    }
}

#[cfg(not(windows))]
fn restrict_to_owner(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_installation_gets_separate_folders_and_a_pointer() {
        let t = tempfile::tempdir().unwrap();
        let (app, docs, root) = (t.path().join("app"), t.path().join("Dokumenty"), t.path().join("C").join("Nosse"));
        std::fs::create_dir_all(&app).unwrap();
        let r = apply(&app, &docs, &root, "Jan").unwrap();
        assert_eq!(r.data_dir, docs.join("Nosse"));
        assert_eq!(r.db_dir, root.join("Jan"));
        assert!(r.data_dir.is_dir() && r.db_dir.is_dir() && !r.db_fallback);
        // the pointer now tells every program the same thing
        assert_eq!(pointer::dirs(&app), (r.data_dir.clone(), r.db_dir.clone()));
        // a second start changes nothing
        assert_eq!(apply(&app, &docs, &root, "Jan"), None);
    }

    #[test]
    fn each_account_gets_its_own_database_folder() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Nosse");
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        let ra = apply(&a, &t.path().join("docs_a"), &root, "Ala").unwrap();
        let rb = apply(&b, &t.path().join("docs_b"), &root, "Basia").unwrap();
        assert_ne!(ra.db_dir, rb.db_dir);
        assert_ne!(ra.data_dir, rb.data_dir);
    }

    #[test]
    fn an_existing_installation_is_never_touched() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join(DB_FILE), b"x").unwrap(); // an installation from before the split
        assert_eq!(apply(&app, &t.path().join("docs"), &t.path().join("root"), "Jan"), None);
        assert!(!app.join(POINTER_FILE).exists() && !t.path().join("docs").exists());
        // a pointer chosen by the user is respected as well
        let app2 = t.path().join("app2");
        pointer::write(&app2, &Pointer { data_dir: Some(t.path().join("moje")), db_dir: None }).unwrap();
        assert_eq!(apply(&app2, &t.path().join("docs"), &t.path().join("root"), "Jan"), None);
    }

    #[test]
    fn an_unusable_system_drive_falls_back_to_the_application_directory() {
        let t = tempfile::tempdir().unwrap();
        let blocker = t.path().join("plik");
        std::fs::write(&blocker, b"x").unwrap();
        let app = t.path().join("app");
        let r = apply(&app, &t.path().join("docs"), &blocker.join("Nosse"), "Jan").unwrap();
        assert!(r.db_fallback && !r.restricted);
        assert_eq!(r.db_dir, app);
        assert_eq!(pointer::dirs(&app).1, app);
    }

    #[cfg(windows)]
    #[test]
    fn restricting_a_folder_keeps_it_usable_for_its_owner() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("baza");
        std::fs::create_dir_all(&dir).unwrap();
        restrict_to_owner(&dir).unwrap();
        std::fs::write(dir.join("genea.sqlite"), b"x").unwrap();
        assert_eq!(std::fs::read(dir.join("genea.sqlite")).unwrap(), b"x");
    }

    #[test]
    fn account_names_are_safe_path_segments() {
        assert!(!current_user().is_empty());
        assert!(!current_user().contains(['\\', '/', ':']));
    }
}
