// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Położenie danych (baza + foldery osób): wskaźnik w stałym katalogu aplikacji i kopiowanie do nowego miejsca.
//!
//! Plik `location.json` leży ZAWSZE w katalogu domyślnym (`%APPDATA%\pl.genea.app`), bo tylko tam program wie,
//! gdzie szukać. Reszta ustawień (`settings.json`), baza i foldery osób leżą w katalogu danych.
//! Ścieżki w bazie są względne, więc przeniesienie katalogu danych niczego w bazie nie zmienia.

use std::path::{Path, PathBuf};

pub const POINTER_FILE: &str = "location.json";
pub const DB_FILE: &str = "genea.sqlite";

/// Pozycje katalogu danych, których NIE kopiujemy do nowego miejsca (baza kopiowana osobno spójnym zapisem).
fn skipped(name: &str) -> bool {
    let n = name.to_lowercase();
    n == "cache" || n == "location.json" || n.starts_with(DB_FILE) || n == "settings.json.tmp"
}

/// Wybiera katalog danych: wskazany w `location.json`, a gdy się nie da go użyć — domyślny z ostrzeżeniem.
pub fn resolve_data_dir(default_dir: &Path) -> (PathBuf, Option<String>) {
    let custom = std::fs::read_to_string(default_dir.join(POINTER_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["data_dir"].as_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty());
    match custom {
        None => (default_dir.to_path_buf(), None),
        Some(p) => {
            let dir = PathBuf::from(&p);
            if std::fs::create_dir_all(&dir).is_ok() && dir.is_dir() {
                (dir, None)
            } else {
                (
                    default_dir.to_path_buf(),
                    Some(format!("Nie można użyć folderu danych „{p}” (dysk niedostępny?). Użyto domyślnego: {}.", default_dir.display())),
                )
            }
        }
    }
}

/// Zapisuje wskaźnik na nowe położenie; pusty tekst usuwa wskaźnik (powrót do katalogu domyślnego).
pub fn write_pointer(default_dir: &Path, data_dir: Option<&Path>) -> std::io::Result<()> {
    let file = default_dir.join(POINTER_FILE);
    match data_dir {
        None => match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
        Some(d) => std::fs::write(file, serde_json::to_string_pretty(&serde_json::json!({ "data_dir": d.display().to_string() }))?),
    }
}

/// Czy `inner` leży wewnątrz `outer` (po kanonizacji, jeśli się da).
fn is_inside(inner: &Path, outer: &Path) -> bool {
    canon(inner).starts_with(canon(outer))
}

/// Kanonizacja także dla ścieżki, której jeszcze nie ma: kanonizujemy najbliższy istniejący katalog nadrzędny
/// i dokładamy resztę (bez tego, na Windows, `\\?\C:\x` i `C:\x\nowy` nie dałyby się porównać).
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

/// Kopiuje zawartość katalogu danych (bez bazy, `cache` i wskaźnika) do `dst` i sprawdza rozmiary skopiowanych plików.
/// Bazę kopiuje wołający (spójna kopia przez `VACUUM INTO`). Niczego nie kasuje w źródle.
pub fn copy_data_tree(src: &Path, dst: &Path) -> Result<CopyReport, String> {
    if is_inside(dst, src) {
        return Err("Nowy folder nie może leżeć wewnątrz obecnego katalogu danych.".into());
    }
    std::fs::create_dir_all(dst).map_err(|e| format!("Nie można utworzyć folderu „{}”: {e}", dst.display()))?;
    let mut report = CopyReport { files: 0, bytes: 0 };
    copy_dir(src, dst, &mut report, true)?;
    Ok(report)
}

fn copy_dir(src: &Path, dst: &Path, report: &mut CopyReport, top: bool) -> Result<(), String> {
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
                return Err(format!("Rozmiar pliku {} po skopiowaniu się nie zgadza.", to.display()));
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

    #[test]
    fn domyslny_katalog_gdy_brak_wskaznika() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(resolve_data_dir(d.path()), (d.path().to_path_buf(), None));
    }

    #[test]
    fn wskaznik_zapis_odczyt_i_usuniecie() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("inne_miejsce");
        write_pointer(d.path(), Some(&target)).unwrap();
        let (dir, warn) = resolve_data_dir(d.path());
        assert_eq!((dir.as_path(), warn), (target.as_path(), None));
        assert!(target.is_dir());
        write_pointer(d.path(), None).unwrap();
        write_pointer(d.path(), None).unwrap(); // powtórka bez błędu
        assert_eq!(resolve_data_dir(d.path()).0, d.path());
    }

    #[test]
    fn niedostepny_folder_daje_domyslny_z_ostrzezeniem() {
        let d = tempfile::tempdir().unwrap();
        let blocker = d.path().join("plik");
        std::fs::write(&blocker, b"x").unwrap();
        write_pointer(d.path(), Some(&blocker.join("podfolder"))).unwrap(); // „folder” w środku zwykłego pliku
        let (dir, warn) = resolve_data_dir(d.path());
        assert_eq!(dir, d.path());
        assert!(warn.unwrap().contains("Nie można użyć"));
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
        assert!(src.join(DB_FILE).is_file() && src.join("Drzewo").is_dir()); // źródło nietknięte
    }

    #[test]
    fn nie_kopiuje_do_srodka_wlasnego_katalogu() {
        let s = tempfile::tempdir().unwrap();
        assert!(copy_data_tree(s.path(), &s.path().join("wewnatrz")).is_err());
    }
}
