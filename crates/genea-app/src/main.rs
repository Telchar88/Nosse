// Bez okna konsoli w wersji Release (w Debug zostaje — widać w niej komunikaty błędów).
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

use genea_db::Db;
use tauri::Manager;

struct AppState {
    db: Mutex<Db>,
    data_dir: PathBuf,
    /// Stały katalog aplikacji (tu leży location.json); data_dir może wskazywać gdzie indziej.
    default_dir: PathBuf,
    startup_warning: Option<String>,
    /// Baza była otwierana nowszą wersją programu — okno pyta, czy pracować dalej.
    db_newer: Option<String>,
    /// Ten start nastąpił po powrocie do poprzedniej wersji (`--wycofano=X` od programu startowego).
    rolled_back: Option<String>,
    updates: updates::Updates,
}

type Res<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Otwiera bazę. Baza otwierana wcześniej NOWSZĄ wersją (nowszy schemat albo zapisana nowsza wersja programu) otwiera się
/// mimo to — migracje są wyłącznie dokładające — ale okno ostrzega i pyta, czy pracować dalej (`db_newer`).
/// Po świadomym powrocie do poprzedniej wersji (`rolled_back`) bez ostrzeżenia, a zapisana wersja jest obniżana.
fn open_database(file: &std::path::Path, rolled_back: bool) -> Result<(Db, Option<String>), genea_db::DbError> {
    let own = env!("CARGO_PKG_VERSION");
    let (db, mut newer) = match Db::open(file) {
        Ok(db) => (db, None),
        Err(genea_db::DbError::NewerSchema(found, known)) => {
            (Db::open_with(file, true)?, Some(format!("schemat bazy v{found}, ta wersja programu zna v{known}")))
        }
        Err(e) => return Err(e),
    };
    if let Some(stored) = db.record_app_version(own, rolled_back)? {
        newer = Some(format!("ostatnio otwierała ją Genea {stored}, a uruchomiona jest {own}"));
    }
    Ok((db, if rolled_back { None } else { newer }))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let default_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&default_dir)?;
            let (data_dir, mut startup_warning) = location::resolve_data_dir(&default_dir);
            let rolled_back = std::env::args().find_map(|a| a.strip_prefix("--wycofano=").map(String::from));
            let (db, db_newer) = open_database(&data_dir.join(location::DB_FILE), rolled_back.is_some())?;
            if let Some(w) = backups::auto_backup(&db, &data_dir) {
                startup_warning = Some(startup_warning.map(|x| format!("{x} {w}")).unwrap_or(w));
            }
            app.manage(AppState {
                db: Mutex::new(db),
                data_dir,
                default_dir,
                startup_warning,
                db_newer,
                rolled_back,
                updates: updates::Updates::default(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            updates::update_startup,
            updates::update_settings,
            updates::update_set_auto,
            updates::update_skip,
            updates::update_check,
            updates::update_install,
            updates::update_cancel,
            updates::update_restart,
            updates::quit_app,
            trees::info,
            trees::data_folders,
            trees::media_stats,
            checks::consistency_check,
            persons::merge_preview,
            persons::merge_persons,
            checks::tree_relationships,
            checks::file_check,
            checks::ancestor_coverage,
            persons::possible_duplicates,
            checks::place_index,
            transfer::export_gedcom,
            acts::apply_act_changes,
            media::scan_new_files,
            media::register_new_files,
            reader::scan_open_book,
            reader::scan_image,
            reader::scan_remember,
            reader::scan_books,
            reader::scan_book_rename,
            reader::list_bookmarks,
            reader::save_bookmark,
            reader::delete_bookmark,
            reader::known_surnames,
            reader::attach_scan,
            transfer::export_tree_zip,
            transfer::tree_zip_name,
            checks::inspection_create,
            checks::inspection_apply,
            checks::file_repair,
            transfer::import_tree_zip,
            persons::parent_names,
            trees::get_default_tree,
            trees::set_default_tree,
            backups::get_backup_info,
            backups::save_backup_settings,
            backups::backup_now,
            services::get_services,
            services::save_services,
            services::search_links,
            services::open_url,
            services::default_services,
            storage::get_location,
            storage::check_integrity,
            storage::set_location,
            storage::restart_app,
            trees::list_trees,
            trees::create_tree,
            trees::delete_tree,
            persons::list_persons,
            persons::get_person,
            persons::save_person,
            persons::remove_person,
            transfer::export_genpak,
            transfer::import_genpak,
            residences::list_residences,
            residences::save_residence,
            residences::delete_residence,
            residences::geocode_address,
            residences::map_tile,
            exchange::get_exchange_dir,
            exchange::set_exchange_dir,
            exchange::exchange_publish,
            exchange::exchange_list,
            exchange::sync_plan,
            exchange::sync_apply,
            exchange::save_text_file,
            import::import_preview,
            import::import_commit,
            import::write_excel_template,
            research::list_leads,
            research::list_tree_leads,
            research::save_lead,
            research::delete_lead,
            research::list_questions,
            research::save_question,
            research::delete_question,
            research::list_log,
            research::save_log,
            research::delete_log,
            research::list_review,
            research::save_review,
            research::delete_review,
            research::seed_review,
            research::list_comments,
            research::save_comment,
            research::delete_comment,
            facts::list_facts,
            facts::save_event,
            facts::delete_event,
            facts::save_marriage,
            facts::list_sources,
            facts::save_source,
            facts::delete_source,
            family::get_family,
            family::link_relative,
            family::unlink_relative,
            family::update_marriage,
            media::list_media,
            media::suggest_file,
            media::add_media,
            media::update_media,
            media::delete_media,
            media::media_preview,
            media::open_media
        ])
        .run(tauri::generate_context!())
        .expect("błąd uruchamiania aplikacji Genea");
}
