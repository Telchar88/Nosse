// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The database and file location: information, integrity check, changing the data directory.

use std::path::PathBuf;

use serde::Serialize;

use crate::location;
use crate::{err, AppState, Res};

#[derive(Serialize)]
pub struct LocationInfo {
    data_dir: String,
    default_dir: String,
    custom: bool,
    db_file: String,
    db_megabytes: f64,
    schema_version: u32,
}

#[tauri::command]
pub fn get_location(state: tauri::State<AppState>) -> Res<LocationInfo> {
    let db_file = state.data_dir.join(location::DB_FILE);
    let size = std::fs::metadata(&db_file).map(|m| m.len()).unwrap_or(0);
    Ok(LocationInfo {
        data_dir: state.data_dir.display().to_string(),
        default_dir: state.default_dir.display().to_string(),
        custom: state.data_dir != state.default_dir,
        db_file: db_file.display().to_string(),
        db_megabytes: size as f64 / 1_048_576.0,
        schema_version: state.db.lock().map_err(err)?.schema_version().map_err(err)?,
    })
}

/// An empty list = the database is fine.
#[tauri::command]
pub async fn check_integrity(state: tauri::State<'_, AppState>) -> Res<Vec<String>> {
    state.db.lock().map_err(err)?.integrity_problems().map_err(err)
}

#[derive(Serialize)]
pub struct LocationChange {
    files: usize,
    megabytes: f64,
}

/// Saves the new data location (takes effect after a restart). An empty `path` = back to the default directory.
/// With `copy_data` it copies the database (consistently) and all person folders to the new place; the old data STAYS.
#[tauri::command]
pub async fn set_location(state: tauri::State<'_, AppState>, path: String, copy_data: bool) -> Res<LocationChange> {
    let path = path.trim();
    if path.is_empty() {
        location::write_pointer(&state.default_dir, None).map_err(err)?;
        return Ok(LocationChange { files: 0, megabytes: 0.0 });
    }
    let target = PathBuf::from(path);
    if !target.is_absolute() {
        return Err("Podaj pełną ścieżkę do folderu (np. D:\\Genea\\Dane).".into());
    }
    if target == state.data_dir {
        return Err("To jest już bieżące położenie danych.".into());
    }
    let mut change = LocationChange { files: 0, megabytes: 0.0 };
    if copy_data {
        if target.join(location::DB_FILE).exists() {
            return Err("W nowym folderze jest już baza Genei. Wyłącz kopiowanie, żeby jej użyć, albo wskaż pusty folder.".into());
        }
        let report = location::copy_data_tree(&state.data_dir, &target)?;
        state.db.lock().map_err(err)?.backup_to(&target.join(location::DB_FILE)).map_err(err)?;
        change = LocationChange { files: report.files + 1, megabytes: report.bytes as f64 / 1_048_576.0 };
    } else {
        std::fs::create_dir_all(&target).map_err(|e| format!("Nie można utworzyć folderu: {e}"))?;
    }
    location::write_pointer(&state.default_dir, Some(&target)).map_err(err)?;
    Ok(change)
}

#[tauri::command]
pub fn restart_app<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    app.restart()
}
