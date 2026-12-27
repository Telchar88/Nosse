// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Nosse Foto — an application for retouching old photos and scans.
//! `nosse-photo-core` (pure Rust) processes the whole image; the window is a UI of HTML/JS files in `ui/`.

// No console window in the Release build (in Debug it stays — error messages are visible in it).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod batchqueue;
mod bulkfaces;
mod editing;
mod facecmd;
mod files;
mod link;
mod output;
mod prefs;
mod queue;
mod scan;
mod scancmd;
mod session;
mod updates;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use nosse_photo_core::imageio;
use nosse_photo_core::Img;
use tauri::Manager;

use session::Session;

pub use editing::RectDto;

pub const PREVIEW_MAX_SIDE: usize = 1800;

pub struct AppState {
    session: Mutex<Session>,
    link: Mutex<Option<link::Link>>,
    queue: queue::QueueStore,
    app_dir: PathBuf,
    batch_cancel: Arc<AtomicBool>,
    updates: updates::Updates,
}

/// The result of a command. An error is either a coded message for the user (translated by the interface) or plain text.
pub type Res<T> = Result<T, nosse_core::AppError>;

pub fn err<E: std::fmt::Display>(e: E) -> nosse_core::AppError {
    nosse_core::AppError::Raw(e.to_string())
}

fn jpeg_bytes(img: &Img, q: u8) -> Res<Vec<u8>> {
    imageio::encode(img, "jpg", q, false).map_err(err)
}

/// All translations of the interface as one JSON object `{"<code>": {…}}`, see `locales/` in the repository root.
#[tauri::command]
fn locales() -> String {
    nosse_core::locales::bundle(nosse_core::locales::NOSSE_PHOTO_APP)
}

/// The list of ALL commands exposed to the UI - shared by `main()` and the IPC tests (`ipc_tests`).
macro_rules! all_commands {
    () => {
        tauri::generate_handler![
            $crate::locales,
            $crate::updates::update_startup,
            $crate::updates::update_settings,
            $crate::updates::update_set_auto,
            $crate::updates::update_skip,
            $crate::updates::update_check,
            $crate::updates::update_install,
            $crate::updates::update_cancel,
            $crate::updates::update_restart,
            $crate::updates::quit_app,
            $crate::facecmd::faces_memory_list,
            $crate::facecmd::faces_memory_delete,
            $crate::facecmd::link_open,
            $crate::facecmd::link_close,
            $crate::facecmd::link_persons,
            $crate::facecmd::link_create_person,
            $crate::facecmd::faces_detect,
            $crate::facecmd::faces_list,
            $crate::facecmd::faces_suggest,
            $crate::facecmd::faces_assign,
            $crate::facecmd::faces_unassign,
            $crate::facecmd::faces_reject,
            $crate::facecmd::set_people_tags,
            $crate::facecmd::resolve_conflicts,
            $crate::bulkfaces::seed_scan,
            $crate::bulkfaces::seed_apply,
            $crate::bulkfaces::unknown_scan,
            $crate::bulkfaces::unknown_apply,
            $crate::bulkfaces::face_crop,
            $crate::facecmd::year_of_text,
            $crate::output::save_as,
            $crate::files::thumbnail,
            $crate::scancmd::scan_list,
            $crate::scancmd::scan_max_dpi,
            $crate::scancmd::scan_run,
            $crate::scancmd::scan_dialog,
            $crate::scancmd::scan_default_prefix,
            $crate::batchqueue::queue_list,
            $crate::batchqueue::queue_put,
            $crate::batchqueue::queue_remove,
            $crate::batchqueue::queue_run,
            $crate::batchqueue::get_meta_edit,
            $crate::files::list_dir,
            $crate::editing::get_photo_meta,
            $crate::editing::set_photo_meta,
            $crate::editing::open_image,
            $crate::editing::detect_straighten,
            $crate::editing::apply_straighten,
            $crate::editing::apply_crop,
            $crate::editing::applied_source_ops,
            $crate::editing::original_preview,
            $crate::editing::render,
            $crate::editing::rotate,
            $crate::editing::brush_stroke,
            $crate::editing::brush_undo,
            $crate::editing::brush_clear,
            $crate::editing::brush_has_marks,
            $crate::editing::brush_overlay,
            $crate::output::save_current,
            $crate::output::batch_start,
            $crate::output::batch_cancel,
            $crate::prefs::get_settings,
            $crate::prefs::set_settings,
            $crate::prefs::get_presets,
            $crate::prefs::builtin_presets,
            $crate::prefs::save_user_presets,
            $crate::prefs::info,
            $crate::prefs::open_site
        ]
    };
}

#[cfg(test)]
mod ipc_tests;

fn main() {
    // the former name (Genea): move the application directories (also the main program's, which holds the data pointer)
    // before the window locks them
    nosse_db::legacy::adopt_early("pl.nosse.foto", nosse_db::legacy::OLD_FOTO_ID);
    nosse_db::legacy::adopt_early("pl.nosse.app", nosse_db::legacy::OLD_APP_ID);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let app_dir = nosse_db::legacy::adopt(&app.path().app_data_dir()?, nosse_db::legacy::OLD_FOTO_ID);
            std::fs::create_dir_all(&app_dir)?;
            // whichever program starts first on a fresh account chooses the default places; Nosse shows the welcome
            let (nosse_dir, documents) = link::first_run_dirs(&app_dir, app.path().document_dir().ok());
            nosse_db::firstrun::apply_defaults(&nosse_dir, &documents);
            app.manage(AppState {
                session: Mutex::new(Session::default()),
                link: Mutex::new(None),
                queue: queue::QueueStore { file: app_dir.join("kolejka.json") },
                app_dir,
                batch_cancel: Arc::new(AtomicBool::new(false)),
                updates: updates::Updates::default(),
            });
            Ok(())
        })
        .invoke_handler(all_commands!())
        .run(tauri::generate_context!())
        .expect("błąd uruchamiania aplikacji Nosse Foto");
}
