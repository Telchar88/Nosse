// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The package exchange folder between computers and comparing/merging with a package.

use nosse_core::AppError;
use std::path::PathBuf;

use serde::Serialize;

use crate::backups::{backup_folder, backup_settings_of, local_now};
use crate::settings::{read_settings, settings_path};
use crate::transfer::ExportInfo;
use crate::{err, AppState, Res};
use nosse_db::backup;

pub fn exchange_dir_of(state: &AppState) -> Option<PathBuf> {
    read_settings(state)["exchange_dir"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from)
}

#[tauri::command]
pub fn get_exchange_dir(state: tauri::State<AppState>) -> Option<String> {
    exchange_dir_of(&state).map(|p| p.display().to_string())
}

/// Sets the exchange folder (must exist); an empty text disables the exchange.
#[tauri::command]
pub fn set_exchange_dir(state: tauri::State<AppState>, path: String) -> Res<()> {
    let mut s = read_settings(&state);
    if path.trim().is_empty() {
        s["exchange_dir"] = serde_json::Value::Null;
    } else {
        if !std::path::Path::new(&path).is_dir() {
            return Err(AppError::code("exchange.folderMissing"));
        }
        s["exchange_dir"] = serde_json::Value::String(path);
    }
    std::fs::write(settings_path(&state), serde_json::to_string_pretty(&s).map_err(err)?).map_err(err)
}

#[derive(Serialize)]
pub struct ExchangePack {
    path: String,
    file_name: String,
    platform: String,
    created_at: String,
    megabytes: f64,
    /// A package from the same database as the open one (our own export).
    mine: bool,
}

/// Writes a package to the exchange folder as `nosse_<system>_<database>_<date>.genpak`
/// and removes earlier packages from the same database.
#[tauri::command]
pub async fn exchange_publish(state: tauri::State<'_, AppState>) -> Res<ExportInfo> {
    let dir = exchange_dir_of(&state).ok_or(AppError::code("exchange.chooseFolder"))?;
    if !dir.is_dir() {
        return Err(AppError::code("exchange.folderOffline"));
    }
    let db = state.db.lock().map_err(err)?;
    let short: String = db.db_id().map_err(err)?.simple().to_string().chars().rev().take(8).collect();
    let prefix = format!("nosse_{}_{short}_", std::env::consts::OS);
    // packages written before the rename (Genea) carry this prefix and are replaced the same way
    let legacy = format!("genea_{}_{short}_", std::env::consts::OS);
    let out = dir.join(format!("{prefix}{}.genpak", chrono::Utc::now().format("%Y%m%d-%H%M%S")));
    let r = nosse_sync::export_genpak(&db, &state.data_dir, &out).map_err(err)?;
    // we replace this database's old packages with the new one (only after a successful write)
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if (name.starts_with(&prefix) || name.starts_with(&legacy)) && name.ends_with(".genpak") && e.path() != out {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(ExportInfo { files: r.files, megabytes: r.bytes as f64 / 1_048_576.0, missing: r.missing, hash_mismatch: r.hash_mismatch })
}

/// Packages lying in the exchange folder, newest first.
#[tauri::command]
pub async fn exchange_list(state: tauri::State<'_, AppState>) -> Res<Vec<ExchangePack>> {
    let dir = exchange_dir_of(&state).ok_or(AppError::code("exchange.chooseFolder"))?;
    let my_id = state.db.lock().map_err(err)?.db_id().map_err(err)?.to_string();
    let mut out = Vec::new();
    for e in std::fs::read_dir(&dir).map_err(|e| format!("Nie można odczytać folderu wymiany: {e}"))?.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "genpak") {
            continue;
        }
        let Ok(m) = nosse_sync::read_manifest(&path) else { continue }; // corrupted or newer ones are skipped
        out.push(ExchangePack {
            file_name: e.file_name().to_string_lossy().into_owned(),
            path: path.display().to_string(),
            platform: m.source_platform,
            created_at: m.created_at,
            megabytes: e.metadata().map(|x| x.len() as f64 / 1_048_576.0).unwrap_or(0.0),
            mine: m.source_db_id == my_id,
        });
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(out)
}

/// Compares the database with a `.genpak` package (no database changes) and returns the plan: counts and record-by-record differences.
#[tauri::command]
pub async fn sync_plan(state: tauri::State<'_, AppState>, path: String) -> Res<nosse_sync::SyncPlan> {
    let db = state.db.lock().map_err(err)?;
    nosse_sync::SyncSession::open(std::path::Path::new(&path)).map_err(err)?.plan(&db).map_err(err)
}

#[derive(Serialize)]
pub struct SyncOutcome {
    added: usize,
    updated: usize,
    skipped: usize,
    files_copied: usize,
    folders_created: usize,
    warnings: Vec<String>,
}

/// Merges changes from the package according to the user's decisions (skipped records, choices in conflicts). First a database backup
/// with the suffix "przed_synchronizacja" (rotation does not touch it); without a successful backup nothing changes — as with merging people.
#[tauri::command]
pub async fn sync_apply(state: tauri::State<'_, AppState>, path: String, decisions: nosse_sync::Decisions) -> Res<SyncOutcome> {
    let settings = backup_settings_of(&state);
    let folder = backup_folder(&state.db_dir, &settings);
    let db = state.db.lock().map_err(err)?;
    backup::run(&db, &folder, Some("przed_synchronizacja"), &settings, local_now())
        .map_err(|e| format!("Nie udało się wykonać kopii bazy, więc nic nie zmieniono: {e}"))?;
    let session = nosse_sync::SyncSession::open(std::path::Path::new(&path)).map_err(err)?;
    let r = session.apply(&db, &state.data_dir, &decisions).map_err(err)?;
    Ok(SyncOutcome {
        added: r.added,
        updated: r.updated,
        skipped: r.skipped,
        files_copied: r.files_copied,
        folders_created: r.folders_created,
        warnings: r.warnings,
    })
}

/// Saves text (the comparison report, the tree drawing) where the user points in the save window; `false` = cancelled.
/// The window is opened HERE and the interface never passes a path, so a script in the interface cannot write files on its own.
#[tauri::command]
pub async fn save_text_file<R: tauri::Runtime>(
    window: tauri::WebviewWindow<R>,
    title: String,
    file_name: String,
    filter_name: String,
    extension: String,
    text: String,
) -> Res<bool> {
    use tauri_plugin_dialog::DialogExt;
    if !["txt", "svg"].contains(&extension.as_str()) {
        return Err(format!("Niedozwolony rodzaj pliku: {extension}").into());
    }
    let picked = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title(title)
        .set_file_name(file_name)
        .add_filter(filter_name, &[extension.as_str()])
        .blocking_save_file();
    let Some(picked) = picked else { return Ok(false) };
    let mut path = picked.into_path().map_err(err)?;
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(&extension)) {
        let mut name = path.into_os_string();
        name.push(format!(".{extension}"));
        path = name.into();
    }
    std::fs::write(path, text).map_err(err)?;
    Ok(true)
}
