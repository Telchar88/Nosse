// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The record reader: books, scans, bookmarks, copying a scan to a person.

use nosse_core::AppError;
use std::path::PathBuf;

use base64::Engine;
use nosse_core::files;
use serde::Serialize;
use uuid::Uuid;

use crate::media::add_media;
use crate::preview;
use crate::{err, AppState, Res};

#[derive(Serialize)]
pub struct OpenedBook {
    book: nosse_db::BookView,
    current: String,
}

/// Opens a book (directory) for the given scan: creates/refreshes the book entry and the file list.
#[tauri::command]
pub async fn scan_open_book(state: tauri::State<'_, AppState>, path: String) -> Res<OpenedBook> {
    let p = PathBuf::from(&path);
    let folder = p.parent().ok_or(AppError::code("reader.badPath"))?.to_path_buf();
    let current = p.file_name().map(|s| s.to_string_lossy().to_string()).ok_or(AppError::code("reader.badPath"))?;
    let names = nosse_db::list_scan_files(&folder).map_err(|e| format!("Nie można odczytać katalogu: {e}"))?;
    // the exact name first: on Linux `A.jpg` and `a.jpg` are two scans
    let found = names.iter().find(|n| **n == current).or_else(|| names.iter().find(|n| n.eq_ignore_ascii_case(&current)));
    let current = found.cloned().ok_or(AppError::code("reader.unsupported"))?;
    let folder_s = folder.to_string_lossy().to_string();
    let book = state.db.lock().map_err(err)?.scan_book_open(&folder_s, &nosse_db::suggest_book_name(&folder), &names).map_err(err)?;
    Ok(OpenedBook { book, current })
}

/// A scan as an image to display (JPG/PNG/… unchanged; TIFF as JPEG, the first page).
#[tauri::command]
pub async fn scan_image(path: String) -> Res<String> {
    tauri::async_runtime::spawn_blocking(move || -> Res<String> {
        let p = PathBuf::from(&path);
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mime = match ext.as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "webp" => "image/webp",
            "tif" | "tiff" => return preview::tiff_data_url(&p).map_err(AppError::from),
            _ => return Err(AppError::code("reader.badFormat")),
        };
        let len = std::fs::metadata(&p).map_err(|e| format!("Nie można odczytać pliku: {e}"))?.len();
        if len > 80 * 1024 * 1024 {
            return Err(AppError::code("reader.tooBig"));
        }
        let bytes = std::fs::read(&p).map_err(|e| format!("Nie można odczytać pliku: {e}"))?;
        Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn scan_remember(state: tauri::State<AppState>, book_id: String, file: String, page: i64) -> Res<()> {
    state.db.lock().map_err(err)?.scan_book_position(&book_id, &file, page).map_err(err)
}
#[tauri::command]
pub fn scan_books(state: tauri::State<AppState>) -> Res<Vec<nosse_db::BookSummary>> {
    state.db.lock().map_err(err)?.list_scan_books().map_err(err)
}
#[tauri::command]
pub fn scan_book_rename(state: tauri::State<AppState>, book_id: String, name: String) -> Res<()> {
    state.db.lock().map_err(err)?.scan_book_rename(&book_id, &name).map_err(err)
}
#[tauri::command]
pub fn list_bookmarks(state: tauri::State<AppState>, book_id: String) -> Res<Vec<nosse_db::BookmarkRecord>> {
    state.db.lock().map_err(err)?.list_bookmarks(&book_id).map_err(err)
}
#[tauri::command]
pub fn save_bookmark(state: tauri::State<AppState>, bookmark: nosse_db::BookmarkRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_bookmark(&bookmark).map_err(err)
}
#[tauri::command]
pub fn delete_bookmark(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_bookmark(id).map_err(err)
}
/// Surnames from the database (current and maiden) with occurrence counts — a hint when reading illegible handwriting.
#[tauri::command]
pub fn known_surnames(state: tauri::State<AppState>) -> Res<Vec<(String, usize)>> {
    state.db.lock().map_err(err)?.known_surnames(500).map_err(err)
}

/// Copies a scan page to the person's "dokumenty" folder (in all their trees) with a record marking.
/// When the person already has this file (the same content), it copies nothing and only fills in the missing record marking.
#[tauri::command]
pub async fn attach_scan(
    state: tauri::State<'_, AppState>,
    tree_id: Uuid,
    person_id: Uuid,
    src_path: String,
    description: String,
    date: String,
    certificate_type: String,
) -> Res<String> {
    {
        let db = state.db.lock().map_err(err)?;
        let sha = files::sha256_file(std::path::Path::new(&src_path)).map_err(|e| format!("Nie można odczytać skanu: {e}"))?;
        if let Some(m) = db.list_person_media(person_id).map_err(err)?.into_iter().find(|m| m.sha256 == sha) {
            if m.certificate_type == "None" && certificate_type != "None" {
                db.update_media_meta(m.id, &m.kind, &m.description, &m.date, &certificate_type).map_err(err)?;
                return Ok("marked".into());
            }
            return Ok("exists".into());
        }
    }
    add_media(state, tree_id, person_id, src_path, "Document".into(), description, date, certificate_type).await?;
    Ok("added".into())
}
