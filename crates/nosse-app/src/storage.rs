// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The database and file location: information, integrity check, changing the data directory.

use nosse_core::AppError;
use std::path::PathBuf;

use serde::Serialize;

use crate::location;
use crate::{err, AppState, Res};

#[derive(Serialize)]
pub struct LocationInfo {
    data_dir: String,
    /// The folder of the database, settings and backups (equal to `data_dir` unless set separately).
    db_dir: String,
    default_dir: String,
    custom: bool,
    db_file: String,
    db_megabytes: f64,
    schema_version: u32,
}

#[tauri::command]
pub fn get_location(state: tauri::State<AppState>) -> Res<LocationInfo> {
    let db_file = state.db_dir.join(location::DB_FILE);
    let size = std::fs::metadata(&db_file).map(|m| m.len()).unwrap_or(0);
    Ok(LocationInfo {
        data_dir: state.data_dir.display().to_string(),
        db_dir: state.db_dir.display().to_string(),
        default_dir: state.default_dir.display().to_string(),
        custom: state.data_dir != state.default_dir || state.db_dir != state.data_dir,
        db_file: db_file.display().to_string(),
        db_megabytes: size as f64 / 1_048_576.0,
        schema_version: state.db.lock().map_err(err)?.schema_version().map_err(err)?,
    })
}

#[derive(Serialize)]
pub struct Welcome {
    data_dir: String,
    db_dir: String,
    restricted: bool,
    db_fallback: bool,
}

/// Present only on the very first start of a fresh installation: where the data was put.
#[tauri::command]
pub fn welcome_info(state: tauri::State<AppState>) -> Option<Welcome> {
    state.first_run.as_ref().map(|f| Welcome {
        data_dir: f.data_dir.display().to_string(),
        db_dir: f.db_dir.display().to_string(),
        restricted: f.restricted,
        db_fallback: f.db_fallback,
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

/// A full path typed by the user, or `None` for an empty text.
fn full_path(text: &str, what: &'static str) -> Res<Option<PathBuf>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let p = PathBuf::from(text);
    if !p.is_absolute() {
        return Err(AppError::code(what));
    }
    Ok(Some(p))
}

/// Saves the new data location (takes effect after a restart). An empty `path` = back to the default directory.
/// `db_path` is the optional separate folder for the database, settings and backups (empty = together with the files).
/// With `copy_data` it copies the person folders and the database (consistently) to the new places; the old data STAYS.
#[tauri::command]
pub async fn set_location(
    state: tauri::State<'_, AppState>,
    path: String,
    copy_data: bool,
    db_path: Option<String>,
) -> Res<LocationChange> {
    let target = full_path(&path, "loc.needAbsolute.files")?;
    let db_target = full_path(db_path.as_deref().unwrap_or(""), "loc.needAbsolute.db")?;
    if target.is_none() && db_target.is_none() {
        nosse_db::pointer::forget_database(&state.default_dir).map_err(err)?;
        location::write_pointer(&state.default_dir, None, None).map_err(err)?;
        return Ok(LocationChange { files: 0, megabytes: 0.0 });
    }
    let files_target = target.clone().unwrap_or_else(|| state.default_dir.clone());
    let db_final = db_target.clone().unwrap_or_else(|| files_target.clone());
    if files_target == state.data_dir && db_final == state.db_dir {
        return Err(AppError::code("loc.same"));
    }
    let mut change = LocationChange { files: 0, megabytes: 0.0 };
    if copy_data {
        if db_final.join(location::DB_FILE).exists() {
            return Err(AppError::code("loc.dbExists"));
        }
        if files_target != state.data_dir {
            let report = location::copy_data_tree(&state.data_dir, &files_target)?;
            change = LocationChange { files: report.files, megabytes: report.bytes as f64 / 1_048_576.0 };
        }
        std::fs::create_dir_all(&db_final).map_err(|e| format!("Nie można utworzyć folderu bazy: {e}"))?;
        state.db.lock().map_err(err)?.backup_to(&db_final.join(location::DB_FILE)).map_err(err)?;
        change.files += 1;
        // the settings (including the backup options) travel with the database
        let settings = state.db_dir.join("settings.json");
        if settings.is_file() && state.db_dir != db_final {
            std::fs::copy(&settings, db_final.join("settings.json")).map_err(err)?;
        }
    } else {
        std::fs::create_dir_all(&files_target).map_err(|e| format!("Nie można utworzyć folderu: {e}"))?;
        std::fs::create_dir_all(&db_final).map_err(|e| format!("Nie można utworzyć folderu bazy: {e}"))?;
    }
    // the chosen place may be empty on purpose: the next start may create a database there
    nosse_db::pointer::forget_database(&state.default_dir).map_err(err)?;
    location::write_pointer(&state.default_dir, target.as_deref(), db_target.as_deref()).map_err(err)?;
    Ok(change)
}

/// The path of the database that should be there but is not (the window then shows only the screen for finding it).
#[tauri::command]
pub fn startup_problem(state: tauri::State<AppState>) -> Option<String> {
    state.missing_db.as_ref().map(|p| p.display().to_string())
}

/// The answer to `startup_problem`: the folder where the database is now, or (`create`) where a new, empty one is to be made.
/// Takes effect after a restart.
#[tauri::command]
pub fn use_database_folder(state: tauri::State<AppState>, path: String, create: bool) -> Res<()> {
    if state.missing_db.is_none() {
        return Err(AppError::code("loc.dbExists"));
    }
    let dir = full_path(&path, "loc.needAbsolute.db")?.ok_or(AppError::code("loc.needAbsolute.db"))?;
    match (dir.join(location::DB_FILE).is_file(), create) {
        (false, false) => return Err(AppError::code("loc.noDbThere").with("path", dir.display())),
        (true, true) => return Err(AppError::code("loc.dbExists")),
        _ => {}
    }
    let mut p = nosse_db::pointer::read(&state.default_dir);
    // the files lay together with the database and moved with it (another drive letter, a renamed folder)
    if !create && p.db_dir.is_none() && p.data_dir.as_ref().is_some_and(|d| !d.is_dir()) {
        p.data_dir = Some(dir);
    } else {
        p.db_dir = Some(dir);
    }
    if create {
        nosse_db::pointer::forget_database(&state.default_dir).map_err(err)?;
    }
    nosse_db::pointer::write(&state.default_dir, &p).map_err(err)
}

#[tauri::command]
pub fn restart_app<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    app.restart()
}
