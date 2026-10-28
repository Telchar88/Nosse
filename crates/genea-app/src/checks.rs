// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Checks and reports: data consistency, files and folders, ancestor coverage, inspection through Excel.

use std::path::PathBuf;

use genea_db::Db;
use serde::Serialize;
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::backups::{backup_folder, backup_settings_of, local_now};
use crate::{err, AppState, Res};
use genea_db::backup;

#[tauri::command]
pub fn consistency_check(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<genea_db::ConsistencyIssue>> {
    state.db.lock().map_err(err)?.consistency_check(tree_id).map_err(err)
}

#[tauri::command]
pub fn place_index(state: tauri::State<AppState>, group: bool) -> Res<Vec<genea_db::PlaceRow>> {
    state.db.lock().map_err(err)?.place_index(group).map_err(err)
}

/// Repairs ONE item of the file check (moving a file, creating a folder, renaming a folder).
#[tauri::command]
pub async fn file_repair(
    state: tauri::State<'_, AppState>,
    tree_id: Uuid,
    person_id: Uuid,
    code: String,
    args: Vec<String>,
) -> Res<String> {
    state.db.lock().map_err(err)?.repair_file_issue(tree_id, person_id, &code, &args, &state.data_dir).map_err(err)
}

#[tauri::command]
pub async fn file_check(state: tauri::State<'_, AppState>, tree_id: Uuid) -> Res<Vec<genea_db::ConsistencyIssue>> {
    state.db.lock().map_err(err)?.file_check(tree_id, &state.data_dir).map_err(err)
}

/// The ancestor coverage map of a person (Ahnentafel) up to `generations` generations; read-only.
#[tauri::command]
pub async fn ancestor_coverage(state: tauri::State<'_, AppState>, person_id: Uuid, generations: u32) -> Res<Vec<genea_db::AncestorRow>> {
    use chrono::Datelike;
    let year = chrono::Local::now().year();
    state.db.lock().map_err(err)?.ancestor_coverage(person_id, generations.clamp(1, 12), &state.data_dir, year).map_err(err)
}

/// The tree's links (both ends in the tree) for drawing the graphical tree.
#[tauri::command]
pub fn tree_relationships(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<genea_db::RelRow>> {
    state.db.lock().map_err(err)?.tree_relationships(tree_id).map_err(err)
}

pub fn inspection_path(state: &AppState, db: &Db, tree_id: Uuid) -> Res<PathBuf> {
    let tree = db.list_trees().map_err(err)?.into_iter().find(|t| t.id == tree_id).ok_or("Nie ma takiego drzewa.")?;
    Ok(state.data_dir.join(&tree.folder).join(genea_import::INSPECTION_FILE))
}

#[derive(Serialize)]
pub struct InspectionInfo {
    path: String,
    persons: usize,
    missing: usize,
}

/// Creates (overwrites) the gaps sheet in the tree directory and opens it in Excel.
#[tauri::command]
pub async fn inspection_create<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, AppState>,
    tree_id: Uuid,
) -> Res<InspectionInfo> {
    let db = state.db.lock().map_err(err)?;
    let path = inspection_path(&state, &db, tree_id)?;
    std::fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
    let r = genea_import::inspection_create(&db, tree_id, &path).map_err(err)?;
    let _ = app.opener().open_path(path.to_string_lossy(), None::<&str>);
    Ok(InspectionInfo { path: path.to_string_lossy().into(), persons: r.persons, missing: r.missing })
}

/// Reads corrections from the sheet. A manual database backup is made before the change; without it nothing changes.
#[tauri::command]
pub async fn inspection_apply(state: tauri::State<'_, AppState>, tree_id: Uuid) -> Res<genea_import::InspectionApplyReport> {
    let settings = backup_settings_of(&state);
    let folder = backup_folder(&state.data_dir, &settings);
    let db = state.db.lock().map_err(err)?;
    let path = inspection_path(&state, &db, tree_id)?;
    if !path.is_file() {
        return Err("Nie ma jeszcze arkusza inspekcji — najpierw utwórz go z menu.".into());
    }
    backup::run(&db, &folder, Some("przed_inspekcja"), &settings, local_now())
        .map_err(|e| format!("Nie udało się wykonać kopii bazy, więc nic nie zmieniono: {e}"))?;
    genea_import::inspection_apply(&db, tree_id, &path).map_err(err)
}
