// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Update handling shared by Nosse and Nosse Foto (no Tauri dependency): settings, checking (at most once a day
//! at startup), downloading and preparing the new version. The DATABASE BACKUP is made by the application BEFORE `prepare` — this library does not know the database.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use crate::install::{download, file_matches, stage};
use crate::manifest::{fetch, Manifest};
use crate::sig::embedded_keys;
use crate::{cmp_versions, Layout, DEFAULT_MANIFEST_URL};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    /// Check at startup (at most once a day).
    pub auto_check: bool,
    /// Data ostatniego sprawdzenia (rrrr-MM-dd).
    pub last_check: String,
    /// The version the user told us to skip.
    pub skipped: String,
    /// A different manifest address (tests); empty = the default.
    pub manifest_url: String,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        UpdateSettings { auto_check: true, last_check: String::new(), skipped: String::new(), manifest_url: String::new() }
    }
}

impl UpdateSettings {
    pub const FILE: &'static str = "aktualizacje.json";

    pub fn load(dir: &Path) -> UpdateSettings {
        std::fs::read_to_string(dir.join(Self::FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(Self::FILE), serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }
    pub fn url(&self) -> &str {
        if self.manifest_url.trim().is_empty() {
            DEFAULT_MANIFEST_URL
        } else {
            self.manifest_url.trim()
        }
    }
    /// Whether it is time to check at startup (`today` = yyyy-MM-dd).
    pub fn due(&self, today: &str) -> bool {
        self.auto_check && self.last_check != today
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckResult {
    pub current: String,
    pub latest: String,
    pub notes: String,
    pub date: String,
    /// There is a newer version than the running one.
    pub newer: bool,
    /// The user skipped this version or rolled back from it after a failed start.
    pub skipped: bool,
    pub rejected: bool,
    /// The program runs from an installation (an update can be installed).
    pub installable: bool,
    /// This version is already downloaded and waiting for a restart.
    pub prepared: bool,
    pub size: u64,
}

/// Checks the release manifest. Also returns the manifest itself (for a later install without downloading again).
pub fn check(own_version: &str, settings: &UpdateSettings, layout: Option<&Layout>) -> Result<(CheckResult, Manifest), String> {
    let m = fetch(settings.url(), &embedded_keys())?;
    let st = layout.map(|l| l.state()).unwrap_or_default();
    let r = CheckResult {
        current: own_version.to_string(),
        latest: m.wersja.clone(),
        notes: m.zmiany.clone(),
        date: m.data.clone(),
        newer: cmp_versions(&m.wersja, own_version).is_gt(),
        skipped: settings.skipped == m.wersja,
        rejected: st.rejected.contains(&m.wersja),
        installable: layout.is_some(),
        prepared: st.pending == m.wersja && layout.is_some_and(|l| l.exe_of(&m.wersja, crate::Program::Nosse).is_file()),
        size: m.rozmiar,
    };
    Ok((r, m))
}

/// The directory of downloaded packages (inside the installation directory — the program can write there anyway).
pub fn downloads_dir(layout: &Layout) -> PathBuf {
    layout.root.join("pobrane")
}

/// Downloads (or takes an already downloaded and verified) package and prepares the version. After a successful preparation the package is deleted.
pub fn prepare(layout: &Layout, m: &Manifest, cancel: &AtomicBool, progress: impl FnMut(u64, u64)) -> Result<(), String> {
    let dir = downloads_dir(layout);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Nie można utworzyć katalogu {}: {e}", dir.display()))?;
    let zip = dir.join(format!("Nosse_{}.zip", m.wersja));
    if !file_matches(&zip, m) {
        let _ = std::fs::remove_file(&zip);
        download(m, &zip, cancel, progress)?;
    }
    stage(layout, m, &zip)?;
    let _ = std::fs::remove_file(&zip);
    Ok(())
}

/// A copy of the settings (JSON files from the given directories) to `dest` — next to the database backup, before an update.
pub fn copy_settings(dirs: &[&Path], dest: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut n = 0;
    for (i, d) in dirs.iter().enumerate() {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
                let name = format!("{i}_{}", e.file_name().to_string_lossy());
                std::fs::copy(&p, dest.join(name)).map_err(|e| e.to_string())?;
                n += 1;
            }
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ustawienia_domyslne_i_pora_sprawdzenia() {
        let d = tempfile::tempdir().unwrap();
        let mut s = UpdateSettings::load(d.path());
        assert!(s.auto_check && s.due("2026-10-26"));
        s.last_check = "2026-10-26".into();
        s.save(d.path()).unwrap();
        let s = UpdateSettings::load(d.path());
        assert!(!s.due("2026-10-26") && s.due("2026-10-27"));
        assert_eq!(s.url(), DEFAULT_MANIFEST_URL);
        assert!(!UpdateSettings { auto_check: false, ..s }.due("2026-10-27"));
    }

    #[test]
    fn kopia_ustawien() {
        let a = tempfile::tempdir().unwrap();
        std::fs::write(a.path().join("settings.json"), b"{}").unwrap();
        std::fs::write(a.path().join("genea.sqlite"), b"db").unwrap();
        let out = tempfile::tempdir().unwrap();
        assert_eq!(copy_settings(&[a.path(), Path::new("Z:/nie/ma")], out.path()).unwrap(), 1);
        assert!(out.path().join("0_settings.json").is_file());
    }
}
