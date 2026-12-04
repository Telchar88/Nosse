// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! A person's files (photos, documents), previews and registering new files from disk.

use nosse_core::AppError;
use std::path::PathBuf;

use base64::Engine;
use nosse_core::{files, folders, MediaFile};
use serde::Serialize;
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::preview;
use crate::{err, AppState, Res};

#[tauri::command]
pub fn list_media(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<MediaFile>> {
    state.db.lock().map_err(err)?.list_person_media(person_id).map_err(err)
}

#[derive(Serialize)]
pub struct SuggestedFile {
    file_name: String,
    kind: String,
}

/// Suggests the name and kind of a file picked from disk.
#[tauri::command]
pub fn suggest_file(path: String) -> SuggestedFile {
    let file_name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let kind = files::guess_kind(&file_name).to_string();
    SuggestedFile { file_name, kind }
}

/// Adds a file to a person: copies it to their folder in EVERY tree they belong to,
/// and registers it in the database. The same file (by SHA-256 hash) will not be added twice.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // argumenty polecenia Tauri = pola formularza
pub async fn add_media(
    state: tauri::State<'_, AppState>,
    tree_id: Uuid,
    person_id: Uuid,
    src_path: String,
    kind: String,
    description: String,
    date: String,
    certificate_type: String,
) -> Res<MediaFile> {
    let db = state.db.lock().map_err(err)?;
    let person = db.get_person(person_id).map_err(err)?.ok_or(AppError::code("person.missing"))?;
    let src = PathBuf::from(src_path);
    if !src.is_file() {
        return Err(AppError::code("media.srcMissing"));
    }
    let sha = files::sha256_file(&src).map_err(err)?;
    if db.list_person_media(person_id).map_err(err)?.iter().any(|m| m.sha256 == sha) {
        return Err(AppError::code("media.duplicate"));
    }

    let mut folders_list = Vec::new();
    let mut primary = 0;
    for (tree, rel) in db.person_trees(person_id).map_err(err)? {
        let rel = if rel.is_empty() {
            let r = folders::create_person_folders(&state.data_dir, &tree.folder, &person.first_name, &person.last_name, person.birth_year)
                .map_err(err)?;
            let r = folders::to_db_path(&r);
            db.set_folder_path(tree.id, person_id, &r).map_err(err)?;
            r
        } else {
            rel
        };
        if tree.id == tree_id {
            primary = folders_list.len();
        }
        folders_list.push(rel);
    }
    if folders_list.is_empty() {
        return Err(AppError::code("person.noTree"));
    }

    let placed = files::place_file(&state.data_dir, &folders_list, primary, files::subfolder_for(&kind), &src).map_err(err)?;
    let media = MediaFile {
        id: Uuid::now_v7(),
        person_id,
        file_path: placed.primary_path,
        kind,
        description,
        date,
        certificate_type,
        sha256: placed.sha256,
        size: placed.size,
    };
    db.add_media_file(&media).map_err(err)?;
    Ok(media)
}

#[tauri::command]
pub fn update_media(
    state: tauri::State<AppState>,
    id: Uuid,
    kind: String,
    description: String,
    date: String,
    certificate_type: String,
) -> Res<()> {
    state.db.lock().map_err(err)?.update_media_meta(id, &kind, &description, &date, &certificate_type).map_err(err)
}

/// Removes the database entry; the file on disk stays.
#[tauri::command]
pub fn delete_media(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_media(id).map_err(err)
}

pub fn media_abs_path(state: &AppState, id: Uuid) -> Res<PathBuf> {
    let m = state.db.lock().map_err(err)?.get_media(id).map_err(err)?.ok_or(AppError::code("media.missing"))?;
    // paths in the database are relative; we reject everything that escapes the data directory (also "C:/…")
    files::safe_join(&state.data_dir, &m.file_path).ok_or_else(|| AppError::code("media.unsafePath"))
}

/// A preview of an image, PDF or TIFF as a `data:` address; `None` for formats and sizes the window does not display.
/// A TIFF (the browser does not show it) is turned into a JPEG, the first page. The work goes on in the background so as not to block the window.
#[tauri::command]
pub async fn media_preview(state: tauri::State<'_, AppState>, id: Uuid) -> Res<Option<String>> {
    let path = media_abs_path(&state, id)?;
    tauri::async_runtime::spawn_blocking(move || -> Res<Option<String>> {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mime = match ext.as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "webp" => "image/webp",
            "pdf" => "application/pdf",
            "tif" | "tiff" => "image/tiff",
            _ => return Ok(None),
        };
        let size = std::fs::metadata(&path).map_err(err)?.len();
        // PDF and TIFF scans can be larger than photos; files that are too big are opened in the system program.
        let limit = match mime {
            "application/pdf" => 40,
            "image/tiff" => 80,
            _ => 25,
        } * 1024
            * 1024;
        if size > limit {
            return Ok(None);
        }
        if mime == "image/tiff" {
            return preview::tiff_data_url(&path).map(Some).map_err(AppError::from);
        }
        let bytes = std::fs::read(&path).map_err(|_| "Nie można odczytać pliku (czy jest na dysku?).".to_string())?;
        Ok(Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))))
    })
    .await
    .map_err(err)?
}
/// Opens a file in the system's default program.
#[tauri::command]
pub fn open_media<R: tauri::Runtime>(app: tauri::AppHandle<R>, state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    let path = media_abs_path(&state, id)?;
    if !path.is_file() {
        return Err(AppError::code("media.notOnDisk"));
    }
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(err)
}

#[derive(Serialize)]
pub struct NewFilesInfo {
    count: usize,
    /// (person, file count) — most first
    by_person: Vec<(String, usize)>,
}

/// Files in the tree's person folders that have no database record yet (e.g. copied by Nosse Foto or dropped in by hand).
#[tauri::command]
pub async fn scan_new_files(state: tauri::State<'_, AppState>, tree_id: Uuid) -> Res<NewFilesInfo> {
    let db = state.db.lock().map_err(err)?;
    let found = db.find_unregistered(tree_id, &state.data_dir).map_err(err)?;
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for f in &found {
        *counts.entry(f.person.clone()).or_default() += 1;
    }
    let mut by_person: Vec<(String, usize)> = counts.into_iter().collect();
    by_person.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Ok(NewFilesInfo { count: found.len(), by_person })
}

#[derive(Serialize)]
pub struct RegisterReport {
    found: usize,
    added: usize,
    with_description: usize,
}

/// Registers the files found; the description comes from EXIF tags (the Windows "Tags"), as when adding photos by hand.
#[tauri::command]
pub async fn register_new_files(state: tauri::State<'_, AppState>, tree_id: Uuid) -> Res<RegisterReport> {
    let db = state.db.lock().map_err(err)?;
    let found = db.find_unregistered(tree_id, &state.data_dir).map_err(err)?;
    let (added, with_description) = db
        .register_found(&state.data_dir, &found, |p| {
            nosse_exif::Exif::from_file(p).and_then(|x| x.get_xp(nosse_exif::TAG_XP_KEYWORDS)).unwrap_or_default()
        })
        .map_err(err)?;
    Ok(RegisterReport { found: found.len(), added, with_description })
}
