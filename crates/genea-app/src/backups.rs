// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Database backups (settings, a manual backup and an automatic one at startup).

use std::path::PathBuf;

use genea_db::Db;
use serde::Serialize;

use crate::settings::{read_settings, read_settings_at, write_settings};
use crate::{err, AppState, Res};

use genea_db::backup::{self, BackupFile, BackupSettings};

pub fn backup_settings_of(state: &AppState) -> BackupSettings {
    serde_json::from_value(read_settings(state)["backup"].clone()).unwrap_or_default()
}

pub fn backup_folder(data_dir: &std::path::Path, s: &BackupSettings) -> PathBuf {
    if s.folder.trim().is_empty() {
        data_dir.join("kopie")
    } else {
        PathBuf::from(s.folder.trim())
    }
}

pub fn local_now() -> chrono::NaiveDateTime {
    chrono::Local::now().naive_local()
}

#[derive(Serialize)]
pub struct BackupInfo {
    settings: BackupSettings,
    folder: String,
    default_folder: String,
    files: Vec<BackupFile>,
}

#[tauri::command]
pub fn get_backup_info(state: tauri::State<AppState>) -> Res<BackupInfo> {
    let settings = backup_settings_of(&state);
    let folder = backup_folder(&state.data_dir, &settings);
    Ok(BackupInfo {
        files: backup::list(&folder),
        folder: folder.display().to_string(),
        default_folder: state.data_dir.join("kopie").display().to_string(),
        settings,
    })
}

#[tauri::command]
pub fn save_backup_settings(state: tauri::State<AppState>, settings: BackupSettings) -> Res<()> {
    if settings.keep_count < 1 {
        return Err("Liczba najnowszych kopii do zachowania musi wynosić co najmniej 1.".into());
    }
    let folder = settings.folder.trim();
    if !folder.is_empty() && !std::path::Path::new(folder).is_absolute() {
        return Err("Folder kopii musi być pełną ścieżką (np. D:\\Kopie\\Genea).".into());
    }
    let mut s = read_settings(&state);
    s["backup"] = serde_json::to_value(BackupSettings { folder: folder.to_string(), ..settings }).map_err(err)?;
    write_settings(&state, &s)
}

/// A backup now; a `suffix` (e.g. "before a test") makes it a manual backup that rotation does not touch. Also serves to check the folder.
#[tauri::command]
pub async fn backup_now(state: tauri::State<'_, AppState>, suffix: Option<String>) -> Res<BackupFile> {
    let settings = backup_settings_of(&state);
    let folder = backup_folder(&state.data_dir, &settings);
    let db = state.db.lock().map_err(err)?;
    let path = backup::run(&db, &folder, suffix.as_deref(), &settings, local_now()).map_err(err)?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    backup::list(&folder).into_iter().find(|f| f.name == name).ok_or_else(|| "Kopia nie została zapisana.".to_string())
}

/// The automatic backup at startup (if enabled). An error does not block the start.
pub fn auto_backup(db: &Db, data_dir: &std::path::Path) -> Option<String> {
    let s: BackupSettings = serde_json::from_value(read_settings_at(data_dir)["backup"].clone()).unwrap_or_default();
    if !s.enabled {
        return None;
    }
    backup::run(db, &backup_folder(data_dir, &s), None, &s, local_now()).err().map(|e| format!("Kopia zapasowa nie powiodła się: {e}"))
}
