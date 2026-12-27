// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
// No console window in the Release build (in Debug it stays — error messages are visible in it).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod acts;
mod backups;
mod checks;
mod exchange;
mod facts;
mod family;
mod import;
mod location;
mod media;
mod persons;
mod preview;
mod reader;
mod research;
mod residences;
mod services;
mod settings;
mod storage;
mod transfer;
mod trees;
mod updates;

use std::path::PathBuf;
use std::sync::Mutex;

use nosse_db::Db;
use tauri::Manager;

/// All translations of the interface as one JSON object `{"<code>": {…}}`, see `locales/` in the repository root.
#[tauri::command]
fn locales() -> String {
    nosse_core::locales::bundle(nosse_core::locales::NOSSE_APP)
}

struct AppState {
    db: Mutex<Db>,
    /// The person folders (photos, scans, documents); database paths are relative to it.
    data_dir: PathBuf,
    /// The database, settings.json and the default backup folder (the same as `data_dir` unless configured separately).
    db_dir: PathBuf,
    /// The fixed application directory (location.json lies here); data_dir may point elsewhere.
    default_dir: PathBuf,
    startup_warning: Option<String>,
    /// The database was opened by a newer version of the program — the window asks whether to keep working.
    db_newer: Option<String>,
    /// This start followed a rollback to the previous version (`--wycofano=X` from the launcher).
    rolled_back: Option<String>,
    updates: updates::Updates,
    /// Set when this start chose the default places on a fresh installation (the window shows a welcome).
    first_run: Option<nosse_db::firstrun::FirstRun>,
    /// The database file that should be there but is not. Then `db` is an empty one in memory, and the window shows only the
    /// screen for finding the database.
    missing_db: Option<PathBuf>,
}

/// The result of a command. An error is either a coded message for the user (translated by the interface) or plain text.
type Res<T> = Result<T, nosse_core::AppError>;

fn err<E: std::fmt::Display>(e: E) -> nosse_core::AppError {
    nosse_core::AppError::Raw(e.to_string())
}

/// Opens the database. A database previously opened by a NEWER version (a newer schema or a stored newer program version) opens
/// anyway — migrations are purely additive — but the window warns and asks whether to keep working (`db_newer`).
/// After a deliberate rollback to the previous version (`rolled_back`) there is no warning, and the stored version is lowered.
fn open_database(file: &std::path::Path, rolled_back: bool) -> Result<(Db, Option<String>), nosse_db::DbError> {
    let own = env!("CARGO_PKG_VERSION");
    let (db, mut newer) = match Db::open(file) {
        Ok(db) => (db, None),
        Err(nosse_db::DbError::NewerSchema(found, known)) => {
            (Db::open_with(file, true)?, Some(format!("schemat bazy v{found}, ta wersja programu zna v{known}")))
        }
        Err(e) => return Err(e),
    };
    if let Some(stored) = db.record_app_version(own, rolled_back)? {
        newer = Some(format!("ostatnio otwierała ją Nosse {stored}, a uruchomiona jest {own}"));
    }
    Ok((db, if rolled_back { None } else { newer }))
}

/// The list of ALL commands exposed to the UI. A macro, so it can be used both in main() and in the IPC tests (ipc_tests).
macro_rules! all_commands {
    () => {
        tauri::generate_handler![
            $crate::updates::update_startup,
            $crate::updates::update_settings,
            $crate::updates::update_set_auto,
            $crate::updates::update_skip,
            $crate::updates::update_check,
            $crate::updates::update_install,
            $crate::updates::update_cancel,
            $crate::updates::update_restart,
            $crate::updates::quit_app,
            $crate::trees::info,
            $crate::trees::data_folders,
            $crate::trees::media_stats,
            $crate::checks::consistency_check,
            $crate::persons::merge_preview,
            $crate::persons::merge_persons,
            $crate::checks::tree_relationships,
            $crate::checks::file_check,
            $crate::checks::ancestor_coverage,
            $crate::persons::possible_duplicates,
            $crate::checks::place_index,
            $crate::transfer::export_gedcom,
            $crate::acts::apply_act_changes,
            $crate::media::scan_new_files,
            $crate::media::register_new_files,
            $crate::reader::scan_open_book,
            $crate::reader::scan_image,
            $crate::reader::scan_remember,
            $crate::reader::scan_books,
            $crate::reader::scan_book_rename,
            $crate::reader::list_bookmarks,
            $crate::reader::save_bookmark,
            $crate::reader::delete_bookmark,
            $crate::reader::known_surnames,
            $crate::reader::attach_scan,
            $crate::transfer::export_tree_zip,
            $crate::transfer::tree_zip_name,
            $crate::checks::inspection_create,
            $crate::checks::inspection_apply,
            $crate::checks::file_repair,
            $crate::transfer::import_tree_zip,
            $crate::persons::parent_names,
            $crate::trees::get_default_tree,
            $crate::trees::set_default_tree,
            $crate::backups::get_backup_info,
            $crate::backups::save_backup_settings,
            $crate::backups::backup_now,
            $crate::services::get_services,
            $crate::services::save_services,
            $crate::services::search_links,
            $crate::services::open_url,
            $crate::services::default_services,
            $crate::storage::get_location,
            $crate::locales,
            $crate::storage::welcome_info,
            $crate::storage::check_integrity,
            $crate::storage::set_location,
            $crate::storage::startup_problem,
            $crate::storage::use_database_folder,
            $crate::storage::restart_app,
            $crate::trees::list_trees,
            $crate::trees::create_tree,
            $crate::trees::delete_tree,
            $crate::persons::list_persons,
            $crate::persons::get_person,
            $crate::persons::save_person,
            $crate::persons::remove_person,
            $crate::transfer::export_genpak,
            $crate::transfer::import_genpak,
            $crate::residences::list_residences,
            $crate::residences::save_residence,
            $crate::residences::delete_residence,
            $crate::residences::geocode_address,
            $crate::residences::map_tile,
            $crate::exchange::get_exchange_dir,
            $crate::exchange::set_exchange_dir,
            $crate::exchange::exchange_publish,
            $crate::exchange::exchange_list,
            $crate::exchange::sync_plan,
            $crate::exchange::sync_apply,
            $crate::exchange::save_text_file,
            $crate::import::import_preview,
            $crate::import::import_commit,
            $crate::import::write_excel_template,
            $crate::research::list_leads,
            $crate::research::list_tree_leads,
            $crate::research::save_lead,
            $crate::research::delete_lead,
            $crate::research::list_questions,
            $crate::research::save_question,
            $crate::research::delete_question,
            $crate::research::list_log,
            $crate::research::save_log,
            $crate::research::delete_log,
            $crate::research::list_review,
            $crate::research::save_review,
            $crate::research::delete_review,
            $crate::research::seed_review,
            $crate::research::list_comments,
            $crate::research::save_comment,
            $crate::research::delete_comment,
            $crate::facts::list_facts,
            $crate::facts::save_event,
            $crate::facts::delete_event,
            $crate::facts::save_marriage,
            $crate::facts::list_sources,
            $crate::facts::save_source,
            $crate::facts::delete_source,
            $crate::family::get_family,
            $crate::family::link_relative,
            $crate::family::unlink_relative,
            $crate::family::update_marriage,
            $crate::media::list_media,
            $crate::media::suggest_file,
            $crate::media::add_media,
            $crate::media::update_media,
            $crate::media::delete_media,
            $crate::media::media_preview,
            $crate::media::open_media
        ]
    };
}

#[cfg(test)]
mod ipc_tests;

fn main() {
    // the former name (Genea): move its application directories before the window locks them
    nosse_db::legacy::adopt_early("pl.nosse.app", nosse_db::legacy::OLD_APP_ID);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let default_dir = nosse_db::legacy::adopt(&app.path().app_data_dir()?, nosse_db::legacy::OLD_APP_ID);
            std::fs::create_dir_all(&default_dir)?;
            let documents = app.path().document_dir().unwrap_or_else(|_| default_dir.clone());
            let first_run = nosse_db::firstrun::apply_defaults(&default_dir, &documents);
            let rolled_back = std::env::args().find_map(|a| a.strip_prefix("--wycofano=").map(String::from));
            let missing_db = nosse_db::pointer::missing_database(&default_dir);
            let (data_dir, db_dir, db, db_newer, startup_warning) = if missing_db.is_some() {
                // nothing is created and no backup is made (an empty one would push out the good ones)
                let (data_dir, db_dir) = nosse_db::pointer::dirs(&default_dir);
                (data_dir, db_dir, Db::open_in_memory()?, None, None)
            } else {
                let (data_dir, db_dir, mut warning) = location::resolve_dirs(&default_dir);
                if rolled_back.is_none() {
                    // before the migrations: the system may have replaced the program without the update window and its backup
                    let made = nosse_db::backup::before_new_version(
                        &db_dir.join(location::DB_FILE),
                        env!("CARGO_PKG_VERSION"),
                        backups::local_now(),
                    );
                    if let Err(e) = made {
                        let w = format!("Kopia bazy przed aktualizacją nie powiodła się: {e}");
                        warning = Some(warning.map(|x| format!("{x} {w}")).unwrap_or(w));
                    }
                }
                let (db, db_newer) = open_database(&db_dir.join(location::DB_FILE), rolled_back.is_some())?;
                nosse_db::pointer::mark_database(&default_dir);
                if let Some(w) = backups::auto_backup(&db, &db_dir) {
                    warning = Some(warning.map(|x| format!("{x} {w}")).unwrap_or(w));
                }
                (data_dir, db_dir, db, db_newer, warning)
            };
            app.manage(AppState {
                db: Mutex::new(db),
                data_dir,
                db_dir,
                default_dir,
                startup_warning,
                db_newer,
                rolled_back,
                updates: updates::Updates::default(),
                first_run,
                missing_db,
            });
            Ok(())
        })
        .invoke_handler(all_commands!())
        .run(tauri::generate_context!())
        .expect("błąd uruchamiania aplikacji Nosse");
}
