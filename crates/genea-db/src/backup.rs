// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Kopie zapasowe bazy (port zasad z `DbBackupService.cs`, pkt 38 i 61 opisu wersji C#).
//!
//! Kopia to spójny plik SQLite (`VACUUM INTO`), nazwany `Genea_rrrrMMdd_ggmmss.sqlite`. Rotacja dotyczy WYŁĄCZNIE
//! nazw ściśle w tym formacie; kopia z dopiskiem (`Genea_rrrrMMdd_ggmmss_dopisek.sqlite`, np. ręczna „przed testem”)
//! jest nietykalna. Czas kopii bierzemy z NAZWY (data modyfikacji potrafi się zmienić przy synchronizacji chmurą).
//! Zostaje SUMA: `keep_count` najnowszych + najnowsza z każdego z ostatnich `keep_days` dni
//! + najnowsza z każdego z ostatnich `keep_months` miesięcy.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{Datelike, NaiveDateTime};
use serde::{Deserialize, Serialize};

use crate::{Db, DbError};

const PREFIX: &str = "Genea_";
const EXT: &str = ".sqlite";
const STAMP: &str = "%Y%m%d_%H%M%S";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSettings {
    /// Kopia przy starcie aplikacji.
    pub enabled: bool,
    /// Pusty = folder domyślny (`<katalog danych>/kopie`).
    pub folder: String,
    pub keep_count: u32,
    pub keep_days: u32,
    pub keep_months: u32,
}

impl Default for BackupSettings {
    fn default() -> Self {
        BackupSettings { enabled: true, folder: String::new(), keep_count: 10, keep_days: 14, keep_months: 12 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupFile {
    pub name: String,
    pub size: u64,
    /// Czas z nazwy (rrrr-MM-dd gg:mm:ss) albo pusty, gdy nazwa nie ma znacznika.
    pub created: String,
    /// Kopia nietykalna dla rotacji (ręczna / z dopiskiem / obca nazwa).
    pub manual: bool,
}

/// `Genea_20261024_153000.sqlite`, z dopiskiem: `Genea_20261024_153000_przed_testem.sqlite`.
pub fn backup_name(now: NaiveDateTime, suffix: Option<&str>) -> String {
    let mut name = format!("{PREFIX}{}", now.format(STAMP));
    if let Some(s) = suffix.map(sanitize_suffix).filter(|s| !s.is_empty()) {
        name.push('_');
        name.push_str(&s);
    }
    name.push_str(EXT);
    name
}

fn sanitize_suffix(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '.' { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

/// Czas z nazwy w PEŁNYM formacie automatycznym (bez dopisku); inne nazwy → None.
pub fn parse_auto_name(name: &str) -> Option<NaiveDateTime> {
    let stamp = name.strip_prefix(PREFIX)?.strip_suffix(EXT)?;
    if stamp.len() != 15 {
        return None;
    }
    NaiveDateTime::parse_from_str(stamp, STAMP).ok()
}

/// Które nazwy zostają (czysta funkcja, testowalna bez plików).
pub fn select_to_keep(
    items: &[(String, NaiveDateTime)],
    now: NaiveDateTime,
    keep_count: u32,
    keep_days: u32,
    keep_months: u32,
) -> HashSet<String> {
    let mut sorted: Vec<&(String, NaiveDateTime)> = items.iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0))); // od najnowszej
    let mut keep: HashSet<String> = sorted.iter().take(keep_count as usize).map(|i| i.0.clone()).collect();

    let today = now.date();
    let mut by_day: HashMap<chrono::NaiveDate, &str> = HashMap::new();
    let mut by_month: HashMap<(i32, u32), &str> = HashMap::new();
    for (name, t) in &sorted {
        by_day.entry(t.date()).or_insert(name.as_str()); // pierwsza w kolejności = najnowsza tego dnia
        by_month.entry((t.year(), t.month())).or_insert(name.as_str());
    }
    for (day, name) in &by_day {
        let age = (today - *day).num_days();
        if age >= 0 && age < keep_days as i64 {
            keep.insert((*name).to_string());
        }
    }
    let month_index = |y: i32, m: u32| y * 12 + m as i32 - 1;
    let now_idx = month_index(now.year(), now.month());
    for ((y, m), name) in &by_month {
        let age = now_idx - month_index(*y, *m);
        if age >= 0 && age < keep_months as i32 {
            keep.insert((*name).to_string());
        }
    }
    keep
}

/// Ustawienia kopii i folder kopii zapisane przez Geneę w `<katalog danych>/settings.json` (pusty folder = `<katalog danych>/kopie`).
/// Używa tego Genea Foto, żeby kopia przed aktualizacją trafiła tam, gdzie wszystkie inne.
pub fn settings_of_data_dir(data_dir: &Path) -> (BackupSettings, PathBuf) {
    let v: serde_json::Value =
        std::fs::read_to_string(data_dir.join("settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let s: BackupSettings = serde_json::from_value(v["backup"].clone()).unwrap_or_default();
    let folder = if s.folder.trim().is_empty() { data_dir.join("kopie") } else { PathBuf::from(s.folder.trim()) };
    (s, folder)
}

/// Lista plików w folderze kopii (najnowsze pierwsze).
pub fn list(folder: &Path) -> Vec<BackupFile> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(folder) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with(PREFIX) || !name.ends_with(EXT) {
            continue;
        }
        let size = e.metadata().map(|m| m.len()).unwrap_or(0);
        let auto = parse_auto_name(&name);
        let stamp = name.strip_prefix(PREFIX).and_then(|s| s.get(..15)).and_then(|s| NaiveDateTime::parse_from_str(s, STAMP).ok());
        out.push(BackupFile {
            name,
            size,
            created: stamp.map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default(),
            manual: auto.is_none(),
        });
    }
    out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.name.cmp(&a.name)));
    out
}

/// Usuwa nadmiarowe kopie automatyczne. Zwraca liczbę skasowanych.
pub fn cleanup(folder: &Path, s: &BackupSettings, now: NaiveDateTime) -> usize {
    let items: Vec<(String, NaiveDateTime)> =
        list(folder).into_iter().filter_map(|f| parse_auto_name(&f.name).map(|t| (f.name, t))).collect();
    let keep = select_to_keep(&items, now, s.keep_count, s.keep_days, s.keep_months);
    let mut removed = 0;
    for (name, _) in &items {
        if !keep.contains(name) && std::fs::remove_file(folder.join(name)).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Robi kopię bazy do `folder` (tworzy go w razie potrzeby) i, dla kopii automatycznej (bez dopisku), czyści stare.
pub fn run(db: &Db, folder: &Path, suffix: Option<&str>, s: &BackupSettings, now: NaiveDateTime) -> Result<PathBuf, DbError> {
    std::fs::create_dir_all(folder)
        .map_err(|e| DbError::Invalid(format!("Nie można utworzyć folderu kopii „{}”: {e}", folder.display())))?;
    let dest = folder.join(backup_name(now, suffix));
    if dest.exists() {
        return Ok(dest); // druga kopia w tej samej sekundzie — ta sama zawartość
    }
    db.backup_to(&dest)?;
    if suffix.map(|x| x.trim().is_empty()).unwrap_or(true) {
        cleanup(folder, s, now);
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, NaiveDate};

    fn dt(y: i32, m: u32, d: u32, h: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap()
    }

    #[test]
    fn nazwy_automatyczne_i_z_dopiskiem() {
        let t = dt(2026, 10, 24, 15);
        assert_eq!(backup_name(t, None), "Genea_20261024_150000.sqlite");
        assert_eq!(backup_name(t, Some("przed testem 2.0/1")), "Genea_20261024_150000_przed_testem_2.0_1.sqlite");
        assert_eq!(parse_auto_name("Genea_20261024_150000.sqlite"), Some(t));
        assert_eq!(parse_auto_name("Genea_20261024_150000_przed_testem.sqlite"), None);
        assert_eq!(parse_auto_name("cos.sqlite"), None);
    }

    #[test]
    fn rotacja_symulacja_400_dni_po_3_kopie_dziennie() {
        let now = dt(2026, 10, 24, 20);
        let mut items = Vec::new();
        for back in 0..400 {
            for h in [8, 13, 19] {
                let t = (now - Duration::days(back)).date().and_hms_opt(h, 0, 0).unwrap();
                if t <= now {
                    items.push((backup_name(t, None), t));
                }
            }
        }
        let keep = select_to_keep(&items, now, 10, 14, 12);
        // 10 najnowszych + po jednej z 14 dni + po jednej z 12 miesięcy, z nakładaniem się: kilkadziesiąt, nie setki
        assert!(keep.len() >= 25 && keep.len() <= 45, "zostaje {}", keep.len());
        assert!(keep.contains(&backup_name(now - Duration::hours(1), None))); // najnowsza (19:00 dziś)
                                                                              // najnowsza kopia z dnia sprzed 10 dni zostaje, a starsza z tego samego dnia nie (poza 10 najnowszymi)
        let d10 = (now - Duration::days(10)).date();
        assert!(keep.contains(&backup_name(d10.and_hms_opt(19, 0, 0).unwrap(), None)));
        assert!(!keep.contains(&backup_name(d10.and_hms_opt(8, 0, 0).unwrap(), None)));
        // sprzed 100 dni: tylko po jednej na miesiąc
        let old: Vec<_> = items.iter().filter(|i| (now - i.1).num_days() > 100 && keep.contains(&i.0)).collect();
        let months: HashSet<_> = old.iter().map(|i| (i.1.year(), i.1.month())).collect();
        assert_eq!(old.len(), months.len());
    }

    #[test]
    fn zera_wylaczaja_dni_i_miesiace() {
        let now = dt(2026, 10, 24, 20);
        let items: Vec<_> = (0..30)
            .map(|d| {
                let t = now - Duration::days(d);
                (backup_name(t, None), t)
            })
            .collect();
        assert_eq!(select_to_keep(&items, now, 5, 0, 0).len(), 5);
    }

    #[test]
    fn kopia_czysci_stare_ale_nie_rusza_recznych_i_obcych() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_in_memory().unwrap();
        let s = BackupSettings { enabled: true, folder: String::new(), keep_count: 2, keep_days: 0, keep_months: 0 };
        let now = dt(2026, 10, 24, 20);
        for d in 1..=5 {
            std::fs::write(dir.path().join(backup_name(now - Duration::days(d), None)), b"x").unwrap();
        }
        std::fs::write(dir.path().join("Genea_20200101_000000_przed_testem.sqlite"), b"r").unwrap();
        std::fs::write(dir.path().join("obcy.txt"), b"o").unwrap();
        let out = run(&db, dir.path(), None, &s, now).unwrap();
        assert!(out.exists());
        let names: Vec<_> = list(dir.path()).into_iter().map(|f| f.name).collect();
        assert_eq!(names.iter().filter(|n| parse_auto_name(n).is_some()).count(), 2); // nowa + 1 najnowsza z dawnych
        assert!(names.contains(&"Genea_20200101_000000_przed_testem.sqlite".to_string()));
        assert!(dir.path().join("obcy.txt").exists());
        // ręczna kopia z dopiskiem nie uruchamia rotacji
        let before = list(dir.path()).len();
        run(&db, dir.path(), Some("przed zmiana"), &s, now + Duration::hours(1)).unwrap();
        assert_eq!(list(dir.path()).len(), before + 1);
    }
}
