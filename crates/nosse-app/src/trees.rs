// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Trees: list, create, delete, the default tree, folders in the data directory.

use nosse_core::Tree;
use serde::Serialize;
use uuid::Uuid;

use crate::settings::{read_settings, write_settings};
use crate::{err, AppState, Res};

#[derive(Serialize)]
pub struct Info {
    data_dir: String,
    schema_version: u32,
    version: &'static str,
    startup_warning: Option<String>,
}

#[derive(Serialize)]
pub struct TreeDeleteResult {
    removed: usize,
    detached: usize,
}

#[tauri::command]
pub fn info(state: tauri::State<AppState>) -> Res<Info> {
    let db = state.db.lock().map_err(err)?;
    Ok(Info {
        data_dir: state.data_dir.display().to_string(),
        schema_version: db.schema_version().map_err(err)?,
        version: env!("CARGO_PKG_VERSION"),
        startup_warning: state.startup_warning.clone(),
    })
}

#[tauri::command]
pub fn media_stats(state: tauri::State<AppState>, tree_id: Uuid) -> Res<nosse_db::MediaStats> {
    state.db.lock().map_err(err)?.media_stats(tree_id).map_err(err)
}

#[tauri::command]
pub fn list_trees(state: tauri::State<AppState>) -> Res<Vec<Tree>> {
    state.db.lock().map_err(err)?.list_trees().map_err(err)
}

#[tauri::command]
pub fn create_tree(state: tauri::State<AppState>, name: String, folder: Option<String>) -> Res<Tree> {
    let db = state.db.lock().map_err(err)?;
    let t = db.create_tree_in(&name, folder.as_deref()).map_err(err)?;
    let _ = std::fs::create_dir_all(state.data_dir.join(&t.folder));
    Ok(t)
}

#[derive(Serialize)]
pub struct DataFolder {
    name: String,
    /// a tree that already uses this folder
    used_by: Option<String>,
    /// how many surname folders are inside (a hint that it is a tree folder)
    surnames: usize,
}

/// Folders in the data directory — for choosing a new tree's folder (e.g. a tree copied from version 1). Skips technical ones.
#[tauri::command]
pub fn data_folders(state: tauri::State<AppState>) -> Res<Vec<DataFolder>> {
    let trees = state.db.lock().map_err(err)?.list_trees().map_err(err)?;
    let mut out: Vec<DataFolder> = std::fs::read_dir(&state.data_dir)
        .map_err(err)?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| !n.starts_with('.') && !n.starts_with('_') && !["kopie", "cache", "pobrane"].contains(&n.to_lowercase().as_str()))
        .map(|name| {
            let used_by = trees.iter().find(|t| t.folder.to_lowercase() == name.to_lowercase()).map(|t| t.name.clone());
            let surnames =
                std::fs::read_dir(state.data_dir.join(&name)).map(|rd| rd.flatten().filter(|e| e.path().is_dir()).count()).unwrap_or(0);
            DataFolder { name, used_by, surnames }
        })
        .collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    Ok(out)
}

/// Removes a tree from the database. Folders on disk stay untouched (they are the user's data).
#[tauri::command]
pub fn delete_tree(state: tauri::State<AppState>, tree_id: Uuid) -> Res<TreeDeleteResult> {
    let (removed, detached) = state.db.lock().map_err(err)?.delete_tree(tree_id).map_err(err)?;
    Ok(TreeDeleteResult { removed, detached })
}

/// The tree opened at startup (a setting in settings.json); None when none was chosen.
#[tauri::command]
pub fn get_default_tree(state: tauri::State<AppState>) -> Option<Uuid> {
    read_settings(&state)["default_tree_id"].as_str().and_then(|s| Uuid::parse_str(s).ok())
}

#[tauri::command]
pub fn set_default_tree(state: tauri::State<AppState>, tree_id: Option<Uuid>) -> Res<()> {
    let mut s = read_settings(&state);
    s["default_tree_id"] = tree_id.map(|u| serde_json::Value::String(u.to_string())).unwrap_or(serde_json::Value::Null);
    write_settings(&state, &s)
}
