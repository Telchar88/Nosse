// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The queue of photos for bulk processing (each photo with its own settings).

use nosse_core::AppError;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use nosse_photo_core::exif::PhotoMeta;
use nosse_photo_core::imageio;
use nosse_photo_core::pipeline;
use nosse_photo_core::settings::BrushSettings;
use nosse_photo_core::straighten::{self};
use tauri::{Emitter, Manager};

use crate::output::{with_file_tags, write_outputs, BatchProgress, MetaEdits, SaveOptions};
use crate::{err, facecmd, queue, AppState, Res};

pub fn now_text() -> String {
    // a timestamp with no extra dependencies: seconds since the epoch (the UI does the readable formatting)
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs().to_string()).unwrap_or_default()
}

#[tauri::command]
pub fn queue_list(state: tauri::State<AppState>) -> Vec<queue::QueueItem> {
    state.queue.load_checked()
}

/// Adds or updates a queue entry. A photo with brush strokes does NOT go into the queue (masks do not fit in JSON).
#[tauri::command]
pub fn queue_put(state: tauri::State<AppState>, item: queue::QueueItem) -> Res<()> {
    if state.session.lock().map_err(err)?.has_marks() {
        return Err(AppError::code("queue.brush"));
    }
    state.queue.upsert(item, &now_text()).map_err(AppError::from)
}

#[tauri::command]
pub fn queue_remove(state: tauri::State<AppState>, paths: Vec<String>) -> Res<usize> {
    state.queue.remove(&paths).map_err(AppError::from)
}

/// The description typed by the user for the current photo (None = they changed nothing).
#[tauri::command]
pub fn get_meta_edit(state: tauri::State<AppState>) -> Res<Option<PhotoMeta>> {
    Ok(state.session.lock().map_err(err)?.meta_edit.clone())
}

pub fn process_queue_item(state: &AppState, item: &queue::QueueItem, options: &SaveOptions, cancel: &AtomicBool) -> Res<()> {
    let path = PathBuf::from(&item.source_file);
    let img = imageio::load(&path).map_err(err)?;
    let img =
        if item.angle.abs() > 0.0 || item.crop.is_some() { straighten::apply(&img, item.angle, item.crop.map(Into::into)) } else { img };
    let img = img.rotated(item.rotation);
    let out = pipeline::apply(&img, &item.settings, None, &BrushSettings::default(), Some(cancel)).map_err(|_| "anulowano".to_string())?;
    let mut tags: Vec<String> = item.people.iter().map(|p| p.tag.clone()).collect();
    if item.keep_tags && !tags.is_empty() {
        tags = with_file_tags(&path, item.meta.as_ref(), tags);
    }
    let tags_text = tags.join("; ");
    let meta: MetaEdits = (item.meta.clone(), if tags.is_empty() { None } else { Some(tags) });
    let files = write_outputs(&path, &out, options, &meta)?;
    if item.copy_to_tree && !item.people.is_empty() {
        let ts = facecmd::TreeSave {
            tree_id: item.tree_id.as_deref().and_then(|t| uuid::Uuid::parse_str(t).ok()),
            person_ids: item.people.iter().filter_map(|p| uuid::Uuid::parse_str(&p.id).ok()).collect(),
            copy_what: item.copy_what.clone(),
            kind: item.kind.clone(),
            on_conflict: "keep".into(),
        };
        let r = facecmd::copy_to_tree(state, &files, &ts, &tags_text, &[], 1, 1, 1, 1)?;
        if !r.failed.is_empty() {
            return Err(AppError::code("queue.copyFailed").with("list", r.failed.join("; ")));
        }
    }
    Ok(())
}

/// Processes the whole queue in the background (each photo with its own settings); progress as in a normal batch.
#[tauri::command]
pub fn queue_run<R: tauri::Runtime>(app: tauri::AppHandle<R>, state: tauri::State<AppState>, options: SaveOptions) -> Res<usize> {
    let items = state.queue.load_checked();
    if items.is_empty() {
        return Err(AppError::code("queue.empty"));
    }
    let cancel = state.batch_cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    let total = items.len();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let mut failed = 0usize;
        for (i, item) in items.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let r = process_queue_item(&state, &item, &options, &cancel);
            match &r {
                Ok(()) => {
                    let _ = state.queue.remove(std::slice::from_ref(&item.source_file));
                }
                Err(_) => failed += 1,
            }
            let _ = app.emit(
                "batch-progress",
                BatchProgress {
                    index: i + 1,
                    total,
                    path: item.source_file.clone(),
                    ok: r.is_ok(),
                    message: r.err().map(|e| e.to_string()).unwrap_or_default(),
                },
            );
        }
        let _ =
            app.emit("batch-done", serde_json::json!({ "total": total, "failed": failed, "cancelled": cancel.load(Ordering::Relaxed) }));
    });
    Ok(total)
}
