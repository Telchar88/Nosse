// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Database backups.
//!
//! A backup is a consistent SQLite file (`VACUUM INTO`) named `Nosse_yyyyMMdd_HHmmss.sqlite` (backups made before the rename carry `Genea_` and are recognized the same way). Rotation applies ONLY to
//! names strictly in this format; a backup with a suffix (`Nosse_yyyyMMdd_HHmmss_suffix.sqlite`, e.g. a manual "before a test" one)
//! is untouchable. The backup's time is taken from the NAME (the modification date can change under cloud sync).
//! What stays is a SUM: the `keep_count` newest + the newest of each of the last `keep_days` days
//! + the newest of each of the last `keep_months` months.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{Datelike, NaiveDateTime};
use serde::{Deserialize, Serialize};

use crate::{Db, DbError};

const PREFIX: &str = "Nosse_";
/// The prefix of backups made before the program was renamed (Genea → Nosse): still listed and rotated.
const LEGACY_PREFIX: &str = "Genea_";

/// The name without its prefix (current or legacy).
fn strip_any_prefix(name: &str) -> Option<&str> {
    name.strip_prefix(PREFIX).or_else(|| name.strip_prefix(LEGACY_PREFIX))
}
const EXT: &str = ".sqlite";
const STAMP: &str = "%Y%m%d_%H%M%S";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSettings {
    /// A backup at application startup.
    pub enabled: bool,
    /// Empty = the default folder (`<data dir>/kopie`).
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
    /// The time from the name (yyyy-MM-dd HH:mm:ss) or empty when the name has no timestamp.
    pub created: String,
    /// A backup untouchable by rotation (manual / with a suffix / a foreign name).
    pub manual: bool,
}

/// `Nosse_20261024_153000.sqlite`, z dopiskiem: `Nosse_20261024_153000_przed_testem.sqlite`.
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

/// The time from the name in the FULL automatic format (no suffix); other names → None.
pub fn parse_auto_name(name: &str) -> Option<NaiveDateTime> {
    let stamp = strip_any_prefix(name)?.strip_suffix(EXT)?;
    if stamp.len() != 15 {
        return None;
    }
    NaiveDateTime::parse_from_str(stamp, STAMP).ok()
}

/// Which names stay (a pure function, testable without files).
pub fn select_to_keep(
    items: &[(String, NaiveDateTime)],
    now: NaiveDateTime,
    keep_count: u32,
    keep_days: u32,
    keep_months: u32,
) -> HashSet<String> {
    let mut sorted: Vec<&(String, NaiveDateTime)> = items.iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0))); // from the newest
    let mut keep: HashSet<String> = sorted.iter().take(keep_count as usize).map(|i| i.0.clone()).collect();

    let today = now.date();
    let mut by_day: HashMap<chrono::NaiveDate, &str> = HashMap::new();
    let mut by_month: HashMap<(i32, u32), &str> = HashMap::new();
    for (name, t) in &sorted {
        by_day.entry(t.date()).or_insert(name.as_str()); // first in order = the newest of that day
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

/// The backup settings and backup folder saved by Nosse in `<db dir>/settings.json` (an empty folder = `<db dir>/kopie`).
/// Nosse Foto uses this so that a pre-update backup lands where all the others do.
pub fn settings_of_db_dir(db_dir: &Path) -> (BackupSettings, PathBuf) {
    let v: serde_json::Value =
        std::fs::read_to_string(db_dir.join("settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let s: BackupSettings = serde_json::from_value(v["backup"].clone()).unwrap_or_default();
    let folder = if s.folder.trim().is_empty() { db_dir.join("kopie") } else { PathBuf::from(s.folder.trim()) };
    (s, folder)
}

/// The list of files in the backup folder (newest first).
pub fn list(folder: &Path) -> Vec<BackupFile> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(folder) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if strip_any_prefix(&name).is_none() || !name.ends_with(EXT) {
            continue;
        }
        let size = e.metadata().map(|m| m.len()).unwrap_or(0);
        let auto = parse_auto_name(&name);
        let stamp = strip_any_prefix(&name).and_then(|s| s.get(..15)).and_then(|s| NaiveDateTime::parse_from_str(s, STAMP).ok());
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

/// Removes excess automatic backups. Returns the number deleted.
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

/// Makes a database backup into `folder` (creating it if needed) and, for an automatic backup (no suffix), cleans up old ones.
pub fn run(db: &Db, folder: &Path, suffix: Option<&str>, s: &BackupSettings, now: NaiveDateTime) -> Result<PathBuf, DbError> {
    std::fs::create_dir_all(folder)
        .map_err(|e| DbError::Invalid(format!("Nie można utworzyć folderu kopii „{}”: {e}", folder.display())))?;
    let dest = folder.join(backup_name(now, suffix));
    if dest.exists() {
        return Ok(dest); // a second backup in the same second — the same content
    }
    db.backup_to(&dest)?;
    if suffix.map(|x| x.trim().is_empty()).unwrap_or(true) {
        cleanup(folder, s, now);
    }
    Ok(dest)
}

/// The suffix of the backup made before moving to version `v` (the update window uses the same one).
pub fn update_suffix(v: &str) -> String {
    format!("przed_aktualizacja_{v}")
}

/// Call BEFORE opening the database: on the first start of a newer program version it makes a backup of the database as the previous
/// version left it. Opening runs the migrations, and when the system's package manager (or an installer) replaced the program,
/// nobody had a chance to make one earlier. Returns None when there is nothing to protect: no database yet, the same or a newer
/// version has already opened it, or the update window made such a backup within the last day.
pub fn before_new_version(db_file: &Path, own: &str, now: NaiveDateTime) -> Result<Option<PathBuf>, DbError> {
    use rusqlite::{Connection, OpenFlags};
    if !std::fs::metadata(db_file).is_ok_and(|m| m.len() > 0) {
        return Ok(None);
    }
    let conn = Connection::open_with_flags(db_file, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(std::time::Duration::from_secs(8))?;
    let schema = crate::migrate::current_version(&conn)?;
    // the oldest databases have no `meta` table; without a stored version only a waiting migration tells that the program is newer
    let stored: Option<String> =
        conn.query_row("SELECT value FROM meta WHERE key = 'max_app_version'", [], |r| r.get(0)).ok().filter(|v: &String| !v.is_empty());
    let older = match &stored {
        Some(v) => crate::repo::cmp_version(v, own).is_lt(),
        None => schema > 0 && schema < crate::migrate::SCHEMA_VERSION,
    };
    if !older {
        return Ok(None);
    }
    let (_, folder) = settings_of_db_dir(db_file.parent().unwrap_or(Path::new(".")));
    let suffix = update_suffix(own);
    let ending = format!("_{suffix}{EXT}");
    let recent = (now - chrono::Duration::days(1)).format("%Y-%m-%d %H:%M:%S").to_string();
    if list(&folder).iter().any(|f| f.name.ends_with(&ending) && f.created > recent) {
        return Ok(None);
    }
    std::fs::create_dir_all(&folder)
        .map_err(|e| DbError::Invalid(format!("Nie można utworzyć folderu kopii „{}”: {e}", folder.display())))?;
    let dest = folder.join(backup_name(now, Some(&suffix)));
    if !dest.exists() {
        conn.execute("VACUUM INTO ?1", [dest.to_string_lossy().as_ref()])?;
    }
    Ok(Some(dest))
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
        assert_eq!(backup_name(t, None), "Nosse_20261024_150000.sqlite");
        assert_eq!(backup_name(t, Some("przed testem 2.0/1")), "Nosse_20261024_150000_przed_testem_2.0_1.sqlite");
        assert_eq!(parse_auto_name("Nosse_20261024_150000.sqlite"), Some(t));
        assert_eq!(parse_auto_name("Genea_20261024_150000.sqlite"), Some(t), "kopie sprzed zmiany nazwy");
        assert_eq!(parse_auto_name("Genea_20261024_150000_przed_testem.sqlite"), None);
        assert_eq!(parse_auto_name("cos.sqlite"), None);
    }

    #[test]
    fn kopia_przed_pierwszym_startem_nowszej_wersji() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("genea.sqlite");
        let now = dt(2026, 12, 27, 15);
        assert_eq!(before_new_version(&file, "2.1.0", now).unwrap(), None, "no database yet");
        assert!(!file.exists(), "checking must not create the database");
        {
            // a database left by an older version: an older schema and one tree
            let db = Db::open(&file).unwrap();
            db.create_tree("Rodzina").unwrap();
            db.record_app_version("2.0.9", false).unwrap();
        }
        let raw = rusqlite::Connection::open(&file).unwrap();
        raw.pragma_update(None, "user_version", crate::SCHEMA_VERSION - 1).unwrap();
        drop(raw);
        assert_eq!(before_new_version(&file, "2.0.9", now).unwrap(), None, "the same version");
        assert_eq!(before_new_version(&file, "2.0.8", now).unwrap(), None, "an older version");
        let copy = before_new_version(&file, "2.0.10", now).unwrap().expect("a backup");
        assert!(copy.ends_with("kopie/Nosse_20261227_150000_przed_aktualizacja_2.0.10.sqlite"));
        let c = rusqlite::Connection::open(&copy).unwrap();
        assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0)).unwrap(), crate::SCHEMA_VERSION - 1, "before migrations");
        assert_eq!(c.query_row("SELECT COUNT(*) FROM trees", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        // the program did not manage to open the database: no second copy the same day, a fresh one later
        assert_eq!(before_new_version(&file, "2.0.10", now + Duration::hours(2)).unwrap(), None);
        assert!(before_new_version(&file, "2.0.10", now + Duration::days(3)).unwrap().is_some());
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
        // the 10 newest + one from each of 14 days + one from each of 12 months, overlapping: a few dozen, not hundreds
        assert!(keep.len() >= 25 && keep.len() <= 45, "zostaje {}", keep.len());
        assert!(keep.contains(&backup_name(now - Duration::hours(1), None))); // the newest (19:00 today)
                                                                              // the newest backup from the day 10 days ago stays, and an older one from the same day does not (apart from the 10 newest)
        let d10 = (now - Duration::days(10)).date();
        assert!(keep.contains(&backup_name(d10.and_hms_opt(19, 0, 0).unwrap(), None)));
        assert!(!keep.contains(&backup_name(d10.and_hms_opt(8, 0, 0).unwrap(), None)));
        // from 100 days ago: only one per month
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
        // a manual backup with a suffix does not trigger rotation
        let before = list(dir.path()).len();
        run(&db, dir.path(), Some("przed zmiana"), &s, now + Duration::hours(1)).unwrap();
        assert_eq!(list(dir.path()).len(), before + 1);
    }
}
