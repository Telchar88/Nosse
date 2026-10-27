// Bez okna konsoli w wersji Release (w Debug zostaje — widać w niej komunikaty błędów).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod location;
mod preview;
mod updates;

use std::path::PathBuf;
use std::sync::Mutex;

use base64::Engine;
use genea_core::{extract_year, files, folders, FamilyMember, MediaFile, Person, Relation, Residence, Tree};
use genea_db::Db;
use genea_geo::GeoHit;
use serde::Serialize;
use tauri::Manager;
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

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

#[derive(Serialize)]
struct Info {
    data_dir: String,
    schema_version: u32,
    version: &'static str,
    startup_warning: Option<String>,
}

#[derive(Serialize)]
struct SaveResult {
    person: Person,
    /// Ostrzeżenia do pokazania użytkownikowi (np. nieudane przeniesienie folderu).
    warnings: Vec<String>,
}

#[derive(Serialize)]
struct TreeDeleteResult {
    removed: usize,
    detached: usize,
}

#[tauri::command]
fn info(state: tauri::State<AppState>) -> Res<Info> {
    let db = state.db.lock().map_err(err)?;
    Ok(Info {
        data_dir: state.data_dir.display().to_string(),
        schema_version: db.schema_version().map_err(err)?,
        version: env!("CARGO_PKG_VERSION"),
        startup_warning: state.startup_warning.clone(),
    })
}

#[tauri::command]
fn media_stats(state: tauri::State<AppState>, tree_id: Uuid) -> Res<genea_db::MediaStats> {
    state.db.lock().map_err(err)?.media_stats(tree_id).map_err(err)
}

#[tauri::command]
fn list_trees(state: tauri::State<AppState>) -> Res<Vec<Tree>> {
    state.db.lock().map_err(err)?.list_trees().map_err(err)
}

#[tauri::command]
fn create_tree(state: tauri::State<AppState>, name: String, folder: Option<String>) -> Res<Tree> {
    let db = state.db.lock().map_err(err)?;
    let t = db.create_tree_in(&name, folder.as_deref()).map_err(err)?;
    let _ = std::fs::create_dir_all(state.data_dir.join(&t.folder));
    Ok(t)
}

#[derive(Serialize)]
struct DataFolder {
    name: String,
    /// drzewo, które już używa tego folderu
    used_by: Option<String>,
    /// ile folderów nazwisk jest w środku (podpowiedź, że to folder drzewa)
    surnames: usize,
}

/// Foldery w katalogu danych — do wyboru folderu nowego drzewa (np. drzewa skopiowanego z wersji 1). Pomija techniczne.
#[tauri::command]
fn data_folders(state: tauri::State<AppState>) -> Res<Vec<DataFolder>> {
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

/// Usuwa drzewo z bazy. Foldery na dysku zostają nietknięte (to dane użytkownika).
#[tauri::command]
fn delete_tree(state: tauri::State<AppState>, tree_id: Uuid) -> Res<TreeDeleteResult> {
    let (removed, detached) = state.db.lock().map_err(err)?.delete_tree(tree_id).map_err(err)?;
    Ok(TreeDeleteResult { removed, detached })
}

#[tauri::command]
fn list_persons(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<Person>> {
    state.db.lock().map_err(err)?.list_persons(tree_id).map_err(err)
}

#[tauri::command]
fn consistency_check(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<genea_db::ConsistencyIssue>> {
    state.db.lock().map_err(err)?.consistency_check(tree_id).map_err(err)
}

#[tauri::command]
fn possible_duplicates(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<genea_db::DupGroup>> {
    state.db.lock().map_err(err)?.possible_duplicates(tree_id).map_err(err)
}

#[tauri::command]
fn place_index(state: tauri::State<AppState>, group: bool) -> Res<Vec<genea_db::PlaceRow>> {
    state.db.lock().map_err(err)?.place_index(group).map_err(err)
}

/// Eksport drzewa do GEDCOM 5.5.1 (UTF-8 z BOM, CRLF). Zwraca liczbę zapisanych osób.
#[tauri::command]
async fn export_gedcom(state: tauri::State<'_, AppState>, tree_id: Uuid, path: String) -> Res<usize> {
    let db = state.db.lock().map_err(err)?;
    let tree = db.list_trees().map_err(err)?.into_iter().find(|t| t.id == tree_id).ok_or("Nie ma takiego drzewa.")?;
    let text = genea_import::export_gedcom(&db, &tree).map_err(err)?;
    std::fs::write(&path, text.as_bytes()).map_err(|e| format!("Nie można zapisać pliku: {e}"))?;
    Ok(text.matches(" INDI\r\n").count())
}

#[derive(Serialize)]
struct TreeZipInfo {
    persons: usize,
    relationships: usize,
    files: u64,
    megabytes: f64,
    missing: Vec<String>,
}

/// Kopia jednego drzewa do pliku ZIP (dane + pliki osób).
#[tauri::command]
async fn export_tree_zip(state: tauri::State<'_, AppState>, tree_id: Uuid, path: String) -> Res<TreeZipInfo> {
    let db = state.db.lock().map_err(err)?;
    let mut out = PathBuf::from(path);
    if out.extension().is_none() {
        out.set_extension("zip");
    }
    let r = genea_sync::export_tree(&db, &state.data_dir, tree_id, &out).map_err(err)?;
    Ok(TreeZipInfo {
        persons: r.persons,
        relationships: r.relationships,
        files: r.files,
        megabytes: r.bytes as f64 / 1_048_576.0,
        missing: r.missing,
    })
}

/// Nazwa drzewa zapisana w kopii (sprawdza też, że to kopia drzewa).
#[tauri::command]
async fn tree_zip_name(path: String) -> Res<String> {
    genea_sync::read_tree_name(std::path::Path::new(&path)).map_err(err)
}

/// Odtwarza kopię jako NOWE drzewo; zwraca (id, nazwa, osoby, pliki).
#[tauri::command]
async fn import_tree_zip(state: tauri::State<'_, AppState>, path: String) -> Res<genea_sync::TreeImportReport> {
    let db = state.db.lock().map_err(err)?;
    genea_sync::import_tree(&db, &state.data_dir, std::path::Path::new(&path), None).map_err(err)
}

/// Naprawia JEDNĄ pozycję kontroli plików (przeniesienie pliku, utworzenie folderu, zmiana nazwy folderu).
#[tauri::command]
async fn file_repair(state: tauri::State<'_, AppState>, tree_id: Uuid, person_id: Uuid, code: String, args: Vec<String>) -> Res<String> {
    state.db.lock().map_err(err)?.repair_file_issue(tree_id, person_id, &code, &args, &state.data_dir).map_err(err)
}

#[tauri::command]
async fn file_check(state: tauri::State<'_, AppState>, tree_id: Uuid) -> Res<Vec<genea_db::ConsistencyIssue>> {
    state.db.lock().map_err(err)?.file_check(tree_id, &state.data_dir).map_err(err)
}

/// Mapa pokrycia przodków osoby (Ahnentafel) do `generations` pokoleń; tylko odczyt.
#[tauri::command]
async fn ancestor_coverage(state: tauri::State<'_, AppState>, person_id: Uuid, generations: u32) -> Res<Vec<genea_db::AncestorRow>> {
    use chrono::Datelike;
    let year = chrono::Local::now().year();
    state.db.lock().map_err(err)?.ancestor_coverage(person_id, generations.clamp(1, 12), &state.data_dir, year).map_err(err)
}

/// Powiązania drzewa (oba końce w drzewie) do rysowania drzewa graficznego.
#[tauri::command]
fn tree_relationships(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<genea_db::RelRow>> {
    state.db.lock().map_err(err)?.tree_relationships(tree_id).map_err(err)
}

/// Dokładny podgląd scalenia (cała operacja jest wykonywana i wycofywana): nic nie zmienia w bazie.
#[tauri::command]
fn merge_preview(state: tauri::State<AppState>, keep: Uuid, remove: Uuid) -> Res<genea_db::MergeReport> {
    state.db.lock().map_err(err)?.merge_persons(keep, remove, true).map_err(err)
}

/// Scala rekordy `removes` w `keep` (NIEODWRACALNE dla użytkownika). Najpierw powstaje ręczna kopia bazy z dopiskiem
/// „przed_scalaniem” (rotacja jej nie rusza); bez udanej kopii scalenie się NIE odbywa.
#[tauri::command]
async fn merge_persons(state: tauri::State<'_, AppState>, keep: Uuid, removes: Vec<Uuid>) -> Res<Vec<genea_db::MergeReport>> {
    let settings = backup_settings_of(&state);
    let folder = backup_folder(&state.data_dir, &settings);
    let db = state.db.lock().map_err(err)?;
    backup::run(&db, &folder, Some("przed_scalaniem"), &settings, local_now())
        .map_err(|e| format!("Nie udało się wykonać kopii bazy, więc nic nie scalono: {e}"))?;
    let mut reports = Vec::new();
    for r in removes {
        reports.push(db.merge_persons(keep, r, false).map_err(err)?);
    }
    Ok(reports)
}

// ---------- inspekcja przez Excel ----------

fn inspection_path(state: &AppState, db: &Db, tree_id: Uuid) -> Res<PathBuf> {
    let tree = db.list_trees().map_err(err)?.into_iter().find(|t| t.id == tree_id).ok_or("Nie ma takiego drzewa.")?;
    Ok(state.data_dir.join(&tree.folder).join(genea_import::INSPECTION_FILE))
}

#[derive(Serialize)]
struct InspectionInfo {
    path: String,
    persons: usize,
    missing: usize,
}

/// Tworzy (nadpisuje) arkusz braków w katalogu drzewa i otwiera go w Excelu.
#[tauri::command]
async fn inspection_create(app: tauri::AppHandle, state: tauri::State<'_, AppState>, tree_id: Uuid) -> Res<InspectionInfo> {
    let db = state.db.lock().map_err(err)?;
    let path = inspection_path(&state, &db, tree_id)?;
    std::fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
    let r = genea_import::inspection_create(&db, tree_id, &path).map_err(err)?;
    let _ = app.opener().open_path(path.to_string_lossy(), None::<&str>);
    Ok(InspectionInfo { path: path.to_string_lossy().into(), persons: r.persons, missing: r.missing })
}

/// Wczytuje poprawki z arkusza. Przed zmianą powstaje ręczna kopia bazy; bez niej nic się nie zmienia.
#[tauri::command]
async fn inspection_apply(state: tauri::State<'_, AppState>, tree_id: Uuid) -> Res<genea_import::InspectionApplyReport> {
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

#[tauri::command]
fn parent_names(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<genea_db::ParentNames>> {
    state.db.lock().map_err(err)?.parent_names(tree_id).map_err(err)
}

/// Drzewo otwierane przy starcie (ustawienie w settings.json); None, gdy nie wybrano.
#[tauri::command]
fn get_default_tree(state: tauri::State<AppState>) -> Option<Uuid> {
    read_settings(&state)["default_tree_id"].as_str().and_then(|s| Uuid::parse_str(s).ok())
}

#[tauri::command]
fn set_default_tree(state: tauri::State<AppState>, tree_id: Option<Uuid>) -> Res<()> {
    let mut s = read_settings(&state);
    s["default_tree_id"] = tree_id.map(|u| serde_json::Value::String(u.to_string())).unwrap_or(serde_json::Value::Null);
    write_settings(&state, &s)
}

#[tauri::command]
fn get_person(state: tauri::State<AppState>, id: Uuid) -> Res<Option<Person>> {
    state.db.lock().map_err(err)?.get_person(id).map_err(err)
}

/// Zapisuje osobę. Nowa osoba dostaje folder w drzewie `tree_id`; przy zmianie
/// nazwiska/imienia/roku foldery osoby są przenoszone we wszystkich jej drzewach.
#[tauri::command]
fn save_person(state: tauri::State<AppState>, tree_id: Uuid, mut person: Person, is_new: bool) -> Res<SaveResult> {
    if person.first_name.trim().is_empty() && person.last_name.trim().is_empty() {
        return Err("Podaj imię lub nazwisko.".into());
    }
    person.birth_year = extract_year(&person.birth_date).or(person.birth_year);
    let db = state.db.lock().map_err(err)?;
    let mut warnings = Vec::new();

    if is_new {
        db.insert_person(&person).map_err(err)?;
        let tree = db.list_trees().map_err(err)?.into_iter().find(|t| t.id == tree_id).ok_or("Nie ma takiego drzewa.")?;
        let rel =
            match folders::create_person_folders(&state.data_dir, &tree.folder, &person.first_name, &person.last_name, person.birth_year) {
                Ok(rel) => folders::to_db_path(&rel),
                Err(e) => {
                    warnings.push(format!("Osoba zapisana, ale nie udało się utworzyć folderu: {e}"));
                    String::new()
                }
            };
        db.add_person_to_tree(tree_id, person.id, &rel).map_err(err)?;
    } else {
        db.update_person(&person).map_err(err)?;
        for (tree, old_rel) in db.person_trees(person.id).map_err(err)? {
            if old_rel.is_empty() {
                continue;
            }
            let new_rel =
                PathBuf::from(&tree.folder).join(folders::person_relative_path(&person.first_name, &person.last_name, person.birth_year));
            let new_db = folders::to_db_path(&new_rel);
            if new_db == old_rel {
                continue;
            }
            let (from, to) = (state.data_dir.join(&old_rel), state.data_dir.join(&new_rel));
            // sama zmiana wielkości liter (Windows: „ten sam” folder) — przenosimy przez nazwę tymczasową
            let case_only = new_db.to_lowercase() == old_rel.to_lowercase();
            if case_only && from.exists() {
                let tmp = from.with_file_name(format!(
                    "{}.zmiana_nazwy",
                    from.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
                ));
                match std::fs::rename(&from, &tmp).and_then(|_| std::fs::rename(&tmp, &to)) {
                    Ok(()) => {
                        db.set_folder_path(tree.id, person.id, &new_db).map_err(err)?;
                        db.rename_media_prefix(person.id, &old_rel, &new_db).map_err(err)?;
                    }
                    Err(e) => {
                        if tmp.exists() && !from.exists() {
                            let _ = std::fs::rename(&tmp, &from);
                        }
                        warnings.push(format!("Nie udało się zmienić nazwy folderu w drzewie „{}”: {e}", tree.name));
                    }
                }
                continue;
            }
            if to.exists() {
                warnings.push(format!(
                    "Folder „{}” już istnieje; folder osoby w drzewie „{}” zostaje pod starą nazwą.",
                    new_rel.display(),
                    tree.name
                ));
                continue;
            }
            let moved = to.parent().map(std::fs::create_dir_all).transpose().and_then(|_| {
                if from.exists() {
                    std::fs::rename(&from, &to)
                } else {
                    Ok(())
                }
            });
            match moved {
                Ok(()) => {
                    db.set_folder_path(tree.id, person.id, &new_db).map_err(err)?;
                    // ścieżki plików osoby w tym folderze muszą pójść za folderem
                    db.rename_media_prefix(person.id, &old_rel, &new_db).map_err(err)?;
                }
                Err(e) => warnings.push(format!("Nie udało się przenieść folderu w drzewie „{}”: {e}", tree.name)),
            }
        }
    }
    Ok(SaveResult { person, warnings })
}

/// Usuwa osobę z drzewa (pełne usunięcie tylko, gdy nie ma jej w innych drzewach).
/// Zwraca `true`, gdy osoba została usunięta, `false`, gdy tylko odpięta.
#[tauri::command]
fn remove_person(state: tauri::State<AppState>, tree_id: Uuid, person_id: Uuid) -> Res<bool> {
    state.db.lock().map_err(err)?.remove_person_from_tree(tree_id, person_id).map_err(err)
}

#[derive(Serialize)]
struct ExportInfo {
    files: u64,
    megabytes: f64,
    missing: Vec<String>,
    hash_mismatch: Vec<String>,
}

/// Zapisuje całą bazę z plikami do paczki `.genpak`.
#[tauri::command]
async fn export_genpak(state: tauri::State<'_, AppState>, path: String) -> Res<ExportInfo> {
    let db = state.db.lock().map_err(err)?;
    let mut out = PathBuf::from(path);
    if out.extension().is_none() {
        out.set_extension("genpak");
    }
    let r = genea_sync::export_genpak(&db, &state.data_dir, &out).map_err(err)?;
    Ok(ExportInfo { files: r.files, megabytes: r.bytes as f64 / 1_048_576.0, missing: r.missing, hash_mismatch: r.hash_mismatch })
}

/// Pełny import paczki. Działa tylko, gdy w bazie nie ma żadnych drzew; dotychczasowy plik bazy zostaje zachowany jako
/// `genea.sqlite.przed_importem_<czas>` (każdy import osobno — wcześniejsza kopia nie jest nadpisywana).
#[tauri::command]
async fn import_genpak(state: tauri::State<'_, AppState>, path: String) -> Res<u64> {
    let mut guard = state.db.lock().map_err(err)?;
    if !guard.list_trees().map_err(err)?.is_empty() {
        return Err("Pełny import wymaga pustej bazy (bez drzew). Scalanie z istniejącą bazą pojawi się w kolejnym etapie.".into());
    }
    let path = PathBuf::from(path);
    genea_sync::read_manifest(&path).map_err(err)?;

    let db_file = state.data_dir.join("genea.sqlite");
    let backup = state.data_dir.join(format!("genea.sqlite.przed_importem_{}", local_now().format("%Y%m%d_%H%M%S")));
    *guard = Db::open_in_memory().map_err(err)?; // zwalnia plik bazy
    if let Err(e) = std::fs::rename(&db_file, &backup) {
        // NIE wolno zostać na bazie w pamięci — wszystko wpisane potem przepadłoby po zamknięciu programu
        *guard = Db::open(&db_file).map_err(err)?;
        return Err(format!("Nie można odłożyć obecnej bazy (czy Genea Foto jest otwarta?): {e}"));
    }
    let result = genea_sync::import_full(&path, &state.data_dir);
    if result.is_err() {
        let _ = std::fs::remove_file(&db_file);
        let _ = std::fs::rename(&backup, &db_file);
    }
    *guard = Db::open(&db_file).map_err(err)?;
    Ok(result.map_err(err)?.files)
}

// ---------- moduł badawczy: tropy, pytania, dziennik, lista do przejrzenia, komentarze ----------

use genea_core::research::{CommentRecord, LeadRecord, LeadView, LogRecord, QuestionRecord, ReviewRecord, ReviewView};

#[tauri::command]
fn list_leads(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<LeadRecord>> {
    state.db.lock().map_err(err)?.list_leads(person_id).map_err(err)
}
#[tauri::command]
fn list_tree_leads(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<LeadView>> {
    state.db.lock().map_err(err)?.list_tree_leads(tree_id).map_err(err)
}
#[tauri::command]
fn save_lead(state: tauri::State<AppState>, lead: LeadRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_lead(&lead).map_err(err)
}
#[tauri::command]
fn delete_lead(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_lead(id).map_err(err)
}
#[tauri::command]
fn list_questions(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<QuestionRecord>> {
    state.db.lock().map_err(err)?.list_questions(person_id).map_err(err)
}
#[tauri::command]
fn save_question(state: tauri::State<AppState>, question: QuestionRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_question(&question).map_err(err)
}
#[tauri::command]
fn delete_question(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_question(id).map_err(err)
}
#[tauri::command]
fn list_log(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<LogRecord>> {
    state.db.lock().map_err(err)?.list_log(person_id).map_err(err)
}
#[tauri::command]
fn save_log(state: tauri::State<AppState>, entry: LogRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_log(&entry).map_err(err)
}
#[tauri::command]
fn delete_log(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_log(id).map_err(err)
}
#[tauri::command]
fn list_review(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<ReviewView>> {
    state.db.lock().map_err(err)?.list_review(tree_id).map_err(err)
}
#[tauri::command]
fn save_review(state: tauri::State<AppState>, item: ReviewRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_review(&item).map_err(err)
}
#[tauri::command]
fn delete_review(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_review(id).map_err(err)
}
/// Zasila listę do przejrzenia z kontroli danych (tylko nowe pozycje). Zwraca liczbę dodanych.
#[tauri::command]
fn seed_review(state: tauri::State<AppState>, tree_id: Uuid) -> Res<usize> {
    state.db.lock().map_err(err)?.seed_review_from_check(tree_id).map_err(err)
}
#[tauri::command]
fn list_comments(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<CommentRecord>> {
    state.db.lock().map_err(err)?.list_comments(person_id).map_err(err)
}
#[tauri::command]
fn save_comment(state: tauri::State<AppState>, comment: CommentRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_comment(&comment).map_err(err)
}
#[tauri::command]
fn delete_comment(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_comment(id).map_err(err)
}
// ---------- opcje: kopie zapasowe bazy ----------

use genea_db::backup::{self, BackupFile, BackupSettings};

fn backup_settings_of(state: &AppState) -> BackupSettings {
    serde_json::from_value(read_settings(state)["backup"].clone()).unwrap_or_default()
}

fn backup_folder(data_dir: &std::path::Path, s: &BackupSettings) -> PathBuf {
    if s.folder.trim().is_empty() {
        data_dir.join("kopie")
    } else {
        PathBuf::from(s.folder.trim())
    }
}

fn local_now() -> chrono::NaiveDateTime {
    chrono::Local::now().naive_local()
}

#[derive(Serialize)]
struct BackupInfo {
    settings: BackupSettings,
    folder: String,
    default_folder: String,
    files: Vec<BackupFile>,
}

#[tauri::command]
fn get_backup_info(state: tauri::State<AppState>) -> Res<BackupInfo> {
    let settings = backup_settings_of(&state);
    let folder = backup_folder(&state.data_dir, &settings);
    Ok(BackupInfo {
        files: backup::list(&folder),
        folder: folder.display().to_string(),
        default_folder: state.data_dir.join("kopie").display().to_string(),
        settings,
    })
}

#[tauri::command]
fn save_backup_settings(state: tauri::State<AppState>, settings: BackupSettings) -> Res<()> {
    if settings.keep_count < 1 {
        return Err("Liczba najnowszych kopii do zachowania musi wynosić co najmniej 1.".into());
    }
    let folder = settings.folder.trim();
    if !folder.is_empty() && !std::path::Path::new(folder).is_absolute() {
        return Err("Folder kopii musi być pełną ścieżką (np. D:\\Kopie\\Genea).".into());
    }
    let mut s = read_settings(&state);
    s["backup"] = serde_json::to_value(BackupSettings { folder: folder.to_string(), ..settings }).map_err(err)?;
    write_settings(&state, &s)
}

/// Kopia teraz; `suffix` (np. „przed testem”) robi z niej kopię ręczną, której rotacja nie rusza. Służy też do sprawdzenia folderu.
#[tauri::command]
async fn backup_now(state: tauri::State<'_, AppState>, suffix: Option<String>) -> Res<BackupFile> {
    let settings = backup_settings_of(&state);
    let folder = backup_folder(&state.data_dir, &settings);
    let db = state.db.lock().map_err(err)?;
    let path = backup::run(&db, &folder, suffix.as_deref(), &settings, local_now()).map_err(err)?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    backup::list(&folder).into_iter().find(|f| f.name == name).ok_or_else(|| "Kopia nie została zapisana.".to_string())
}

/// Kopia automatyczna przy starcie (jeśli włączona). Błąd nie blokuje startu.
fn auto_backup(db: &Db, data_dir: &std::path::Path) -> Option<String> {
    let s: BackupSettings = serde_json::from_value(read_settings_at(data_dir)["backup"].clone()).unwrap_or_default();
    if !s.enabled {
        return None;
    }
    backup::run(db, &backup_folder(data_dir, &s), None, &s, local_now()).err().map(|e| format!("Kopia zapasowa nie powiodła się: {e}"))
}

// ---------- opcje: serwisy internetowe ----------

use genea_core::services::{self, SearchService};

#[tauri::command]
fn get_services(state: tauri::State<AppState>) -> Res<Vec<SearchService>> {
    let mut settings = read_settings(&state);
    let stored: Option<Vec<SearchService>> =
        serde_json::from_value(settings["services"].clone()).ok().filter(|l: &Vec<SearchService>| !l.is_empty());
    let seeded = settings["services_seed"].as_u64().unwrap_or(0) as u32;
    let (list, changed) = match stored {
        None => (services::defaults(), true),
        Some(mut l) => {
            let c = services::merge_new_defaults(&mut l, seeded);
            (l, c || seeded < services::DEFAULTS_VERSION)
        }
    };
    if changed {
        settings["services"] = serde_json::to_value(&list).map_err(err)?;
        settings["services_seed"] = serde_json::json!(services::DEFAULTS_VERSION);
        write_settings(&state, &settings)?;
    }
    Ok(list)
}

#[tauri::command]
fn save_services(state: tauri::State<AppState>, list: Vec<SearchService>) -> Res<()> {
    for s in &list {
        if s.name.trim().is_empty() || s.url_template.trim().is_empty() {
            return Err("Każdy serwis musi mieć nazwę i szablon adresu.".into());
        }
        if s.category != services::CATEGORY_SEARCH && s.category != services::CATEGORY_GRAVE {
            return Err(format!("Nieznany rodzaj serwisu „{}”.", s.category));
        }
    }
    let mut settings = read_settings(&state);
    settings["services"] = serde_json::to_value(&list).map_err(err)?;
    settings["services_seed"] = serde_json::json!(services::DEFAULTS_VERSION);
    write_settings(&state, &settings)
}

#[tauri::command]
fn default_services() -> Vec<SearchService> {
    services::defaults()
}

// ---------- wyszukiwanie osoby w serwisach internetowych ----------

#[derive(serde::Deserialize)]
struct SearchInput {
    #[serde(default)]
    first_name: String,
    #[serde(default)]
    last_name: String,
    #[serde(default)]
    locality: String,
    #[serde(default)]
    voivodeship: String,
    #[serde(default)]
    country: String,
}

#[derive(Serialize)]
struct SearchLink {
    name: String,
    url: String,
}

/// Adresy do otwarcia: włączone serwisy danej kategorii ("search" albo "grave") z wstawionymi danymi osoby.
/// Kod Geneteki wynika z województwa; bez znanego województwa pole `{wg}` dostaje domyślne (małopolskie).
#[tauri::command]
fn search_links(state: tauri::State<AppState>, category: String, query: SearchInput) -> Res<Vec<SearchLink>> {
    let list = get_services(state)?;
    let q = services::SearchQuery {
        geneteka_code: services::geneteka_code(&query.voivodeship).map(str::to_string),
        first_name: query.first_name,
        last_name: query.last_name,
        locality: query.locality,
        voivodeship_name: query.voivodeship,
        country: query.country,
    };
    Ok(list
        .into_iter()
        .filter(|s| s.enabled && s.category == category)
        .map(|s| SearchLink { url: services::build_url(&s.url_template, &q), name: s.name })
        .collect())
}

/// Otwiera adres w domyślnej przeglądarce. Tylko http/https (nigdy pliki ani inne schematy).
#[tauri::command]
fn open_url(app: tauri::AppHandle, url: String) -> Res<()> {
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return Err("Dozwolone są tylko adresy http i https.".into());
    }
    app.opener().open_url(u, None::<&str>).map_err(err)
}

// ---------- opcje: baza danych i położenie plików ----------

#[derive(Serialize)]
struct LocationInfo {
    data_dir: String,
    default_dir: String,
    custom: bool,
    db_file: String,
    db_megabytes: f64,
    schema_version: u32,
}

#[tauri::command]
fn get_location(state: tauri::State<AppState>) -> Res<LocationInfo> {
    let db_file = state.data_dir.join(location::DB_FILE);
    let size = std::fs::metadata(&db_file).map(|m| m.len()).unwrap_or(0);
    Ok(LocationInfo {
        data_dir: state.data_dir.display().to_string(),
        default_dir: state.default_dir.display().to_string(),
        custom: state.data_dir != state.default_dir,
        db_file: db_file.display().to_string(),
        db_megabytes: size as f64 / 1_048_576.0,
        schema_version: state.db.lock().map_err(err)?.schema_version().map_err(err)?,
    })
}

/// Pusta lista = baza w porządku.
#[tauri::command]
async fn check_integrity(state: tauri::State<'_, AppState>) -> Res<Vec<String>> {
    state.db.lock().map_err(err)?.integrity_problems().map_err(err)
}

#[derive(Serialize)]
struct LocationChange {
    files: usize,
    megabytes: f64,
}

/// Zapisuje nowe położenie danych (działa po restarcie). Pusty `path` = powrót do katalogu domyślnego.
/// Z `copy_data` kopiuje bazę (spójnie) i wszystkie foldery osób do nowego miejsca; stare dane ZOSTAJĄ.
#[tauri::command]
async fn set_location(state: tauri::State<'_, AppState>, path: String, copy_data: bool) -> Res<LocationChange> {
    let path = path.trim();
    if path.is_empty() {
        location::write_pointer(&state.default_dir, None).map_err(err)?;
        return Ok(LocationChange { files: 0, megabytes: 0.0 });
    }
    let target = PathBuf::from(path);
    if !target.is_absolute() {
        return Err("Podaj pełną ścieżkę do folderu (np. D:\\Genea\\Dane).".into());
    }
    if target == state.data_dir {
        return Err("To jest już bieżące położenie danych.".into());
    }
    let mut change = LocationChange { files: 0, megabytes: 0.0 };
    if copy_data {
        if target.join(location::DB_FILE).exists() {
            return Err("W nowym folderze jest już baza Genei. Wyłącz kopiowanie, żeby jej użyć, albo wskaż pusty folder.".into());
        }
        let report = location::copy_data_tree(&state.data_dir, &target)?;
        state.db.lock().map_err(err)?.backup_to(&target.join(location::DB_FILE)).map_err(err)?;
        change = LocationChange { files: report.files + 1, megabytes: report.bytes as f64 / 1_048_576.0 };
    } else {
        std::fs::create_dir_all(&target).map_err(|e| format!("Nie można utworzyć folderu: {e}"))?;
    }
    location::write_pointer(&state.default_dir, Some(&target)).map_err(err)?;
    Ok(change)
}

#[tauri::command]
fn restart_app(app: tauri::AppHandle) {
    app.restart()
}
// ---------- folder wymiany paczek (wspólny udział) ----------

fn settings_path(state: &AppState) -> PathBuf {
    state.data_dir.join("settings.json")
}

fn read_settings_at(data_dir: &std::path::Path) -> serde_json::Value {
    std::fs::read_to_string(data_dir.join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

fn read_settings(state: &AppState) -> serde_json::Value {
    read_settings_at(&state.data_dir)
}

fn write_settings(state: &AppState, s: &serde_json::Value) -> Res<()> {
    std::fs::write(settings_path(state), serde_json::to_string_pretty(s).map_err(err)?).map_err(err)
}

fn exchange_dir_of(state: &AppState) -> Option<PathBuf> {
    read_settings(state)["exchange_dir"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from)
}

#[tauri::command]
fn get_exchange_dir(state: tauri::State<AppState>) -> Option<String> {
    exchange_dir_of(&state).map(|p| p.display().to_string())
}

/// Ustawia folder wymiany (musi istnieć); pusty tekst wyłącza wymianę.
#[tauri::command]
fn set_exchange_dir(state: tauri::State<AppState>, path: String) -> Res<()> {
    let mut s = read_settings(&state);
    if path.trim().is_empty() {
        s["exchange_dir"] = serde_json::Value::Null;
    } else {
        if !std::path::Path::new(&path).is_dir() {
            return Err("Ten folder nie istnieje albo nie jest dostępny.".into());
        }
        s["exchange_dir"] = serde_json::Value::String(path);
    }
    std::fs::write(settings_path(&state), serde_json::to_string_pretty(&s).map_err(err)?).map_err(err)
}

#[derive(Serialize)]
struct ExchangePack {
    path: String,
    file_name: String,
    platform: String,
    created_at: String,
    megabytes: f64,
    /// Paczka z tej samej bazy co otwarta (własny eksport).
    mine: bool,
}

/// Zapisuje paczkę do folderu wymiany jako `genea_<system>_<baza>_<data>.genpak`
/// i usuwa poprzednie paczki z tej samej bazy.
#[tauri::command]
async fn exchange_publish(state: tauri::State<'_, AppState>) -> Res<ExportInfo> {
    let dir = exchange_dir_of(&state).ok_or("Najpierw wskaż folder wymiany.")?;
    if !dir.is_dir() {
        return Err("Folder wymiany jest niedostępny (czy udział sieciowy jest połączony?).".into());
    }
    let db = state.db.lock().map_err(err)?;
    let short: String = db.db_id().map_err(err)?.simple().to_string().chars().rev().take(8).collect();
    let prefix = format!("genea_{}_{short}_", std::env::consts::OS);
    let out = dir.join(format!("{prefix}{}.genpak", chrono::Utc::now().format("%Y%m%d-%H%M%S")));
    let r = genea_sync::export_genpak(&db, &state.data_dir, &out).map_err(err)?;
    // stare paczki tej bazy zastępujemy nową (dopiero po udanym zapisie)
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(&prefix) && name.ends_with(".genpak") && e.path() != out {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(ExportInfo { files: r.files, megabytes: r.bytes as f64 / 1_048_576.0, missing: r.missing, hash_mismatch: r.hash_mismatch })
}

/// Paczki leżące w folderze wymiany, najnowsze pierwsze.
#[tauri::command]
async fn exchange_list(state: tauri::State<'_, AppState>) -> Res<Vec<ExchangePack>> {
    let dir = exchange_dir_of(&state).ok_or("Najpierw wskaż folder wymiany.")?;
    let my_id = state.db.lock().map_err(err)?.db_id().map_err(err)?.to_string();
    let mut out = Vec::new();
    for e in std::fs::read_dir(&dir).map_err(|e| format!("Nie można odczytać folderu wymiany: {e}"))?.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "genpak") {
            continue;
        }
        let Ok(m) = genea_sync::read_manifest(&path) else { continue }; // uszkodzone lub nowsze pomijamy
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

// ---------- porównywanie i scalanie z paczką ----------

/// Porównuje bazę z paczką `.genpak` (bez zmian w bazie) i zwraca plan: liczby i różnice rekord po rekordzie.
#[tauri::command]
async fn sync_plan(state: tauri::State<'_, AppState>, path: String) -> Res<genea_sync::SyncPlan> {
    let db = state.db.lock().map_err(err)?;
    genea_sync::SyncSession::open(std::path::Path::new(&path)).map_err(err)?.plan(&db).map_err(err)
}

#[derive(Serialize)]
struct SyncOutcome {
    added: usize,
    updated: usize,
    skipped: usize,
    files_copied: usize,
    folders_created: usize,
    warnings: Vec<String>,
}

/// Scala zmiany z paczki wg decyzji użytkownika (pominięte rekordy, wybory w konfliktach). Najpierw kopia bazy
/// z dopiskiem „przed_synchronizacja” (rotacja jej nie rusza); bez udanej kopii nic się nie zmienia — jak przy scalaniu osób.
#[tauri::command]
async fn sync_apply(state: tauri::State<'_, AppState>, path: String, decisions: genea_sync::Decisions) -> Res<SyncOutcome> {
    let settings = backup_settings_of(&state);
    let folder = backup_folder(&state.data_dir, &settings);
    let db = state.db.lock().map_err(err)?;
    backup::run(&db, &folder, Some("przed_synchronizacja"), &settings, local_now())
        .map_err(|e| format!("Nie udało się wykonać kopii bazy, więc nic nie zmieniono: {e}"))?;
    let session = genea_sync::SyncSession::open(std::path::Path::new(&path)).map_err(err)?;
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

/// Zapisuje tekst do pliku (raport z porównania).
#[tauri::command]
fn save_text_file(path: String, text: String) -> Res<()> {
    std::fs::write(path, text).map_err(err)
}

// ---------- import GEDCOM / Excel ----------

#[derive(Serialize)]
struct PreviewRow {
    index: usize,
    name: String,
    born: String,
    died: String,
    gender: String,
    occupation: String,
    places: usize,
    /// GEDCOM: osoba o tym identyfikatorze jest już w drzewie; Excel: ta sama osoba (nazwisko, imię, rok ur.).
    exists: bool,
}

#[derive(Serialize)]
struct ImportPreview {
    rows: Vec<PreviewRow>,
    families: usize,
    warnings: Vec<String>,
    encoding: String,
}

#[derive(Serialize)]
struct ImportOutcome {
    tree_id: Uuid,
    added: usize,
    skipped_existing: usize,
    spouse_links: usize,
    child_links: usize,
    warnings: Vec<String>,
}

fn load_source(path: &str, kind: &str) -> Res<(genea_import::ImportSource, String)> {
    match kind {
        "gedcom" => {
            let bytes = std::fs::read(path).map_err(|e| format!("Nie można odczytać pliku: {e}"))?;
            let (text, enc) = genea_import::decode_text(&bytes);
            Ok((genea_import::parse_gedcom(&text), enc.to_string()))
        }
        "excel" => Ok((genea_import::read_xlsx(std::path::Path::new(path)).map_err(err)?, "xlsx".into())),
        _ => Err("Nieznany rodzaj pliku.".into()),
    }
}

/// Czyta plik i zwraca podgląd (bez zapisu do bazy).
#[tauri::command]
async fn import_preview(state: tauri::State<'_, AppState>, path: String, kind: String, tree_id: Option<Uuid>) -> Res<ImportPreview> {
    let (src, encoding) = load_source(&path, &kind)?;
    let db = state.db.lock().map_err(err)?;
    let existing: Vec<Person> = match tree_id {
        Some(t) if kind == "excel" => db.list_persons(t).map_err(err)?,
        _ => Vec::new(),
    };
    let key = |first: &str, last: &str, year: Option<i32>| (first.trim().to_lowercase(), last.trim().to_lowercase(), year);
    let known: std::collections::HashSet<_> = existing.iter().map(|p| key(&p.first_name, &p.last_name, p.birth_year)).collect();
    let mut rows = Vec::with_capacity(src.persons.len());
    for (index, p) in src.persons.iter().enumerate() {
        let exists = match (tree_id, kind.as_str()) {
            (Some(t), "gedcom") if !p.source_id.is_empty() => db.find_person_by_gedcom(t, &p.source_id).map_err(err)?.is_some(),
            (Some(_), "excel") => known.contains(&key(&p.first_name, &p.last_name, p.birth_year())),
            _ => false,
        };
        rows.push(PreviewRow {
            index,
            name: p.display_name(),
            born: p.birth_date.clone(),
            died: p.death_date.clone(),
            gender: match p.gender {
                Some(true) => "M",
                Some(false) => "K",
                None => "",
            }
            .into(),
            occupation: p.occupation.clone(),
            places: p.residences.len(),
            exists,
        });
    }
    Ok(ImportPreview { rows, families: src.families.len(), warnings: src.warnings, encoding })
}

/// Zapisuje wybrane osoby do istniejącego drzewa albo do nowego (`new_tree_name`), w jednej transakcji.
#[tauri::command]
async fn import_commit(
    state: tauri::State<'_, AppState>,
    path: String,
    kind: String,
    tree_id: Option<Uuid>,
    new_tree_name: Option<String>,
    new_tree_folder: Option<String>,
    selected: Vec<usize>,
) -> Res<ImportOutcome> {
    let (src, _) = load_source(&path, &kind)?;
    let db = state.db.lock().map_err(err)?;
    let data_dir = state.data_dir.clone();
    let out = db
        .with_transaction(|db| {
            let tree = match (tree_id, new_tree_name.as_deref()) {
                (Some(id), _) => db
                    .list_trees()?
                    .into_iter()
                    .find(|t| t.id == id)
                    .ok_or_else(|| genea_db::DbError::Invalid("Nie ma takiego drzewa.".into()))?,
                (None, Some(name)) => db.create_tree_in(name, new_tree_folder.as_deref())?,
                (None, None) => return Err(genea_db::DbError::Invalid("Wybierz drzewo docelowe.".into())),
            };
            let r = genea_import::commit(db, &data_dir, &tree, &src, &selected).map_err(|e| genea_db::DbError::Invalid(e.to_string()))?;
            Ok(ImportOutcome {
                tree_id: tree.id,
                added: r.added,
                skipped_existing: r.skipped_existing,
                spouse_links: r.spouse_links,
                child_links: r.child_links,
                warnings: r.warnings,
            })
        })
        .map_err(err)?;
    Ok(out)
}

/// Zapisuje pusty szablon Excela do wypełnienia.
#[tauri::command]
fn write_excel_template(path: String) -> Res<()> {
    let mut p = PathBuf::from(path);
    if p.extension().is_none() {
        p.set_extension("xlsx");
    }
    genea_import::write_template(&p).map_err(err)
}

// ---------- rodzina ----------

#[tauri::command]
fn get_family(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<FamilyMember>> {
    state.db.lock().map_err(err)?.family_of(person_id).map_err(err)
}

/// Łączy dwie istniejące osoby: `relative` jest dla `person_id` ojcem, matką, mężem, żoną,
/// synem albo córką. Dla dziecka można podać drugiego rodzica.
#[tauri::command]
fn link_relative(
    state: tauri::State<AppState>,
    person_id: Uuid,
    relative_id: Uuid,
    relation: Relation,
    other_parent_id: Option<Uuid>,
) -> Res<()> {
    state.db.lock().map_err(err)?.link_relative(person_id, relative_id, relation, other_parent_id).map(|_| ()).map_err(err)
}

/// Usuwa powiązanie rodzinne (same osoby zostają).
#[tauri::command]
fn unlink_relative(state: tauri::State<AppState>, relationship_id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.remove_relationship(relationship_id).map_err(err)
}

#[tauri::command]
fn update_marriage(state: tauri::State<AppState>, relationship_id: Uuid, date: String, place: String, notes: String) -> Res<()> {
    state.db.lock().map_err(err)?.update_relationship(relationship_id, date.trim(), place.trim(), notes.trim()).map_err(err)
}

// ---------- fakty z życia, uczestnicy, źródła ----------

use genea_core::facts::{EventRecord, FactsView, ParticipantRecord, SourceListItem, SourceRecord};

/// Zdarzenia i małżeństwa osoby + znaczniki przy datach. „Poświadczona” = osoba ma plik-akt danego rodzaju
/// i ten plik naprawdę leży na dysku (jak w wersji Windows); sam wpis w bazie nie wystarcza.
#[tauri::command]
fn list_facts(state: tauri::State<AppState>, person_id: Uuid) -> Res<FactsView> {
    let db = state.db.lock().map_err(err)?;
    let mut v = db.person_facts(person_id).map_err(err)?;
    let media = db.list_person_media(person_id).map_err(err)?;
    let has = |cert: &str| media.iter().any(|m| m.certificate_type == cert && state.data_dir.join(&m.file_path).is_file());
    if has("BirthCertificate") {
        v.birth_badge = "certificate".into();
    }
    if has("DeathCertificate") {
        v.death_badge = "certificate".into();
    }
    let marriage_cert = has("MarriageCertificate");
    for f in v.facts.iter_mut().filter(|f| f.owner == "marriage") {
        f.certified = marriage_cert;
    }
    Ok(v)
}

#[tauri::command]
fn save_event(state: tauri::State<AppState>, event: EventRecord, participants: Vec<ParticipantRecord>) -> Res<()> {
    state.db.lock().map_err(err)?.save_event(&event, &participants).map_err(err)
}

#[tauri::command]
fn delete_event(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_event(id).map_err(err)
}

#[tauri::command]
fn save_marriage(
    state: tauri::State<AppState>,
    relationship_id: Uuid,
    date: String,
    place: String,
    notes: String,
    source_id: Option<Uuid>,
    witnesses: Vec<ParticipantRecord>,
) -> Res<()> {
    state.db.lock().map_err(err)?.save_marriage(relationship_id, &date, &place, &notes, source_id, &witnesses).map_err(err)
}

#[tauri::command]
fn list_sources(state: tauri::State<AppState>) -> Res<Vec<SourceListItem>> {
    state.db.lock().map_err(err)?.list_sources().map_err(err)
}

#[tauri::command]
fn save_source(state: tauri::State<AppState>, source: SourceRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_source(&source).map_err(err)
}

#[tauri::command]
fn delete_source(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_source(id).map_err(err)
}
// ---------- miejsca zamieszkania ----------

#[tauri::command]
fn list_residences(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<Residence>> {
    state.db.lock().map_err(err)?.list_residences(person_id).map_err(err)
}

#[tauri::command]
fn save_residence(state: tauri::State<AppState>, mut residence: Residence) -> Res<()> {
    if residence.city.trim().is_empty() && residence.street.trim().is_empty() {
        return Err("Podaj miejscowość lub ulicę.".into());
    }
    if residence.latitude.is_some_and(|v| !(-90.0..=90.0).contains(&v))
        || residence.longitude.is_some_and(|v| !(-180.0..=180.0).contains(&v))
    {
        return Err("Współrzędne poza zakresem (szerokość −90…90, długość −180…180).".into());
    }
    // Lata do sortowania/mapy wyliczamy z dat, gdy mają rok; inaczej zostaje to, co było (np. z migracji).
    if let Some(y) = extract_year(&residence.date_from) {
        residence.year_from = Some(y);
    }
    if let Some(y) = extract_year(&residence.date_to) {
        residence.year_to = Some(y);
    }
    state.db.lock().map_err(err)?.save_residence(&residence).map_err(err)
}

#[tauri::command]
fn delete_residence(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_residence(id).map_err(err)
}

/// Szuka współrzędnych adresu w Nominatim (OpenStreetMap).
#[tauri::command]
async fn geocode_address(street: String, house_number: String, city: String, region: String, country: String) -> Res<Vec<GeoHit>> {
    let q = genea_geo::build_query(&street, &house_number, &city, &region, &country);
    genea_geo::geocode(&q).map_err(err)
}

/// Kafelek mapy jako adres `data:` (pobierany przez program, z pamięcią podręczną na dysku).
#[tauri::command]
async fn map_tile(state: tauri::State<'_, AppState>, z: u32, x: u32, y: u32) -> Res<String> {
    let bytes = genea_geo::tile_cached(&state.data_dir.join("cache").join("tiles"), z, x, y).map_err(err)?;
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

// ---------- pliki osoby ----------

#[tauri::command]
fn list_media(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<MediaFile>> {
    state.db.lock().map_err(err)?.list_person_media(person_id).map_err(err)
}

#[derive(Serialize)]
struct SuggestedFile {
    file_name: String,
    kind: String,
}

/// Podpowiada nazwę i rodzaj pliku wybranego z dysku.
#[tauri::command]
fn suggest_file(path: String) -> SuggestedFile {
    let file_name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let kind = files::guess_kind(&file_name).to_string();
    SuggestedFile { file_name, kind }
}

/// Dodaje plik osobie: kopiuje go do jej folderu w KAŻDYM drzewie, do którego należy,
/// i rejestruje w bazie. Ten sam plik (po skrócie SHA-256) nie zostanie dodany dwa razy.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // argumenty polecenia Tauri = pola formularza
async fn add_media(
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
    let person = db.get_person(person_id).map_err(err)?.ok_or("Nie ma takiej osoby.")?;
    let src = PathBuf::from(src_path);
    if !src.is_file() {
        return Err("Nie znaleziono wybranego pliku.".into());
    }
    let sha = files::sha256_file(&src).map_err(err)?;
    if db.list_person_media(person_id).map_err(err)?.iter().any(|m| m.sha256 == sha) {
        return Err("Ta osoba ma już ten plik (taka sama zawartość).".into());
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
        return Err("Osoba nie należy do żadnego drzewa.".into());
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
fn update_media(
    state: tauri::State<AppState>,
    id: Uuid,
    kind: String,
    description: String,
    date: String,
    certificate_type: String,
) -> Res<()> {
    state.db.lock().map_err(err)?.update_media_meta(id, &kind, &description, &date, &certificate_type).map_err(err)
}

/// Usuwa wpis z bazy; plik na dysku zostaje.
#[tauri::command]
fn delete_media(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_media(id).map_err(err)
}

fn media_abs_path(state: &AppState, id: Uuid) -> Res<PathBuf> {
    let m = state.db.lock().map_err(err)?.get_media(id).map_err(err)?.ok_or("Nie ma takiego pliku.")?;
    // ścieżki w bazie są względne; odrzucamy wszystko, co wychodzi poza katalog danych (także „C:/…”)
    files::safe_join(&state.data_dir, &m.file_path).ok_or_else(|| "Niebezpieczna ścieżka pliku.".to_string())
}

/// Podgląd obrazu, PDF lub TIFF jako adres `data:`; `None` dla formatów i rozmiarów, których okno nie wyświetla.
/// TIFF (przeglądarka go nie pokazuje) jest zamieniany na JPEG, pierwsza strona. Praca idzie w tle, żeby nie blokować okna.
#[tauri::command]
async fn media_preview(state: tauri::State<'_, AppState>, id: Uuid) -> Res<Option<String>> {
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
        // Skany PDF i TIFF bywają większe od zdjęć; za duże pliki otwiera się w programie systemowym.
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
            return preview::tiff_data_url(&path).map(Some);
        }
        let bytes = std::fs::read(&path).map_err(|_| "Nie można odczytać pliku (czy jest na dysku?).".to_string())?;
        Ok(Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))))
    })
    .await
    .map_err(err)?
}
/// Otwiera plik w domyślnym programie systemu.
#[tauri::command]
fn open_media(app: tauri::AppHandle, state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    let path = media_abs_path(&state, id)?;
    if !path.is_file() {
        return Err("Pliku nie ma na dysku.".into());
    }
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(err)
}

// ---------- czytnik aktów: księgi, skany, zakładki ----------

#[derive(Serialize)]
struct OpenedBook {
    book: genea_db::BookView,
    current: String,
}

/// Otwiera księgę (katalog) dla wskazanego skanu: zakłada/odświeża wpis księgi i listę plików.
#[tauri::command]
async fn scan_open_book(state: tauri::State<'_, AppState>, path: String) -> Res<OpenedBook> {
    let p = PathBuf::from(&path);
    let folder = p.parent().ok_or("Nieprawidłowa ścieżka.")?.to_path_buf();
    let current = p.file_name().map(|s| s.to_string_lossy().to_string()).ok_or("Nieprawidłowa ścieżka.")?;
    let names = genea_db::list_scan_files(&folder).map_err(|e| format!("Nie można odczytać katalogu: {e}"))?;
    if !names.iter().any(|n| n.eq_ignore_ascii_case(&current)) {
        return Err("To nie jest obsługiwany skan (JPG, PNG, TIFF, BMP, GIF, WebP).".into());
    }
    let current = names.iter().find(|n| n.eq_ignore_ascii_case(&current)).cloned().unwrap_or(current);
    let folder_s = folder.to_string_lossy().to_string();
    let book = state.db.lock().map_err(err)?.scan_book_open(&folder_s, &genea_db::suggest_book_name(&folder), &names).map_err(err)?;
    Ok(OpenedBook { book, current })
}

/// Skan jako obraz do wyświetlenia (JPG/PNG/… bez zmian; TIFF jako JPEG, pierwsza strona).
#[tauri::command]
async fn scan_image(path: String) -> Res<String> {
    tauri::async_runtime::spawn_blocking(move || -> Res<String> {
        let p = PathBuf::from(&path);
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mime = match ext.as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "webp" => "image/webp",
            "tif" | "tiff" => return preview::tiff_data_url(&p),
            _ => return Err("Nieobsługiwany format skanu.".into()),
        };
        let len = std::fs::metadata(&p).map_err(|e| format!("Nie można odczytać pliku: {e}"))?.len();
        if len > 80 * 1024 * 1024 {
            return Err("Skan jest zbyt duży (ponad 80 MB).".into());
        }
        let bytes = std::fs::read(&p).map_err(|e| format!("Nie można odczytać pliku: {e}"))?;
        Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    })
    .await
    .map_err(err)?
}

#[tauri::command]
fn scan_remember(state: tauri::State<AppState>, book_id: String, file: String, page: i64) -> Res<()> {
    state.db.lock().map_err(err)?.scan_book_position(&book_id, &file, page).map_err(err)
}
#[tauri::command]
fn scan_books(state: tauri::State<AppState>) -> Res<Vec<genea_db::BookSummary>> {
    state.db.lock().map_err(err)?.list_scan_books().map_err(err)
}
#[tauri::command]
fn scan_book_rename(state: tauri::State<AppState>, book_id: String, name: String) -> Res<()> {
    state.db.lock().map_err(err)?.scan_book_rename(&book_id, &name).map_err(err)
}
#[tauri::command]
fn list_bookmarks(state: tauri::State<AppState>, book_id: String) -> Res<Vec<genea_db::BookmarkRecord>> {
    state.db.lock().map_err(err)?.list_bookmarks(&book_id).map_err(err)
}
#[tauri::command]
fn save_bookmark(state: tauri::State<AppState>, bookmark: genea_db::BookmarkRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_bookmark(&bookmark).map_err(err)
}
#[tauri::command]
fn delete_bookmark(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_bookmark(id).map_err(err)
}
/// Nazwiska z bazy (bieżące i panieńskie) z liczbą wystąpień — podpowiedź przy odczycie nieczytelnego pisma.
#[tauri::command]
fn known_surnames(state: tauri::State<AppState>) -> Res<Vec<(String, usize)>> {
    state.db.lock().map_err(err)?.known_surnames(500).map_err(err)
}

/// Kopiuje stronę skanu do folderu „dokumenty” osoby (we wszystkich jej drzewach) z oznaczeniem aktu.
/// Gdy osoba ma już ten plik (ta sama zawartość), nic nie kopiuje, a brakujące oznaczenie aktu tylko uzupełnia.
#[tauri::command]
async fn attach_scan(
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

// ---------- rejestracja nowych plików z dysku ----------

#[derive(Serialize)]
struct NewFilesInfo {
    count: usize,
    /// (osoba, liczba plików) — najwięcej pierwsze
    by_person: Vec<(String, usize)>,
}

/// Pliki w folderach osób drzewa, które nie mają jeszcze rekordu w bazie (np. skopiowane przez Genea Foto albo wrzucone ręcznie).
#[tauri::command]
async fn scan_new_files(state: tauri::State<'_, AppState>, tree_id: Uuid) -> Res<NewFilesInfo> {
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
struct RegisterReport {
    found: usize,
    added: usize,
    with_description: usize,
}

/// Rejestruje znalezione pliki; opis bierze z tagów EXIF („Tagi” systemu Windows), jak przy ręcznym dodawaniu zdjęć.
#[tauri::command]
async fn register_new_files(state: tauri::State<'_, AppState>, tree_id: Uuid) -> Res<RegisterReport> {
    let db = state.db.lock().map_err(err)?;
    let found = db.find_unregistered(tree_id, &state.data_dir).map_err(err)?;
    let (added, with_description) = db
        .register_found(&state.data_dir, &found, |p| {
            genea_exif::Exif::from_file(p).and_then(|x| x.get_xp(genea_exif::TAG_XP_KEYWORDS)).unwrap_or_default()
        })
        .map_err(err)?;
    Ok(RegisterReport { found: found.len(), added, with_description })
}

// ---------- propozycje uzupełnienia danych osób z aktu (czytnik aktów) ----------

#[derive(serde::Deserialize)]
struct FieldChange {
    person_id: Uuid,
    /// birth_date | birth_place | death_date | death_place
    field: String,
    value: String,
}

#[derive(serde::Deserialize)]
struct MarriageChange {
    relationship_id: Uuid,
    date: Option<String>,
    place: Option<String>,
    source_id: Option<Uuid>,
}

/// Zapisuje zatwierdzone przez człowieka zmiany z aktu. Data urodzenia ustawia też rok urodzenia; folderów NIE przemianowujemy
/// (po pkt 53 wersji Windows rozjazd nazwy to tylko kosmetyka, a przemianowanie przy okazji zapisu aktu byłoby niespodzianką).
#[tauri::command]
fn apply_act_changes(state: tauri::State<AppState>, changes: Vec<FieldChange>, marriages: Vec<MarriageChange>) -> Res<usize> {
    let db = state.db.lock().map_err(err)?;
    let mut n = 0;
    db.with_transaction(|db| {
        let mut people: std::collections::HashMap<Uuid, Person> = std::collections::HashMap::new();
        for c in &changes {
            if let std::collections::hash_map::Entry::Vacant(e) = people.entry(c.person_id) {
                if let Some(p) = db.get_person(c.person_id)? {
                    e.insert(p);
                }
            }
            let Some(p) = people.get_mut(&c.person_id) else { continue };
            match c.field.as_str() {
                "birth_date" => {
                    p.birth_date = c.value.clone();
                    if let Some(y) = extract_year(&c.value) {
                        p.birth_year = Some(y);
                    }
                }
                "birth_place" => p.birth_place = c.value.clone(),
                "death_date" => p.death_date = c.value.clone(),
                "death_place" => p.death_place = c.value.clone(),
                _ => continue,
            }
            n += 1;
        }
        for p in people.values() {
            db.update_person(p)?;
        }
        for mch in &marriages {
            let Some(mut row) =
                db.raw_rows("relationships")?.into_iter().find(|r| r.id == mch.relationship_id.to_string() && r.deleted_at.is_none())
            else {
                continue;
            };
            if let Some(d) = &mch.date {
                row.fields.insert("date".into(), Some(d.clone()));
            }
            if let Some(pl) = &mch.place {
                row.fields.insert("place".into(), Some(pl.clone()));
            }
            if let Some(s) = mch.source_id {
                row.fields.insert("source_id".into(), Some(s.to_string()));
            }
            db.raw_upsert("relationships", &row)?;
            n += 1;
        }
        Ok(())
    })
    .map_err(err)?;
    Ok(n)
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
            if let Some(w) = auto_backup(&db, &data_dir) {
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
            info,
            data_folders,
            media_stats,
            consistency_check,
            merge_preview,
            merge_persons,
            tree_relationships,
            file_check,
            ancestor_coverage,
            possible_duplicates,
            place_index,
            export_gedcom,
            apply_act_changes,
            scan_new_files,
            register_new_files,
            scan_open_book,
            scan_image,
            scan_remember,
            scan_books,
            scan_book_rename,
            list_bookmarks,
            save_bookmark,
            delete_bookmark,
            known_surnames,
            attach_scan,
            export_tree_zip,
            tree_zip_name,
            inspection_create,
            inspection_apply,
            file_repair,
            import_tree_zip,
            parent_names,
            get_default_tree,
            set_default_tree,
            get_backup_info,
            save_backup_settings,
            backup_now,
            get_services,
            save_services,
            search_links,
            open_url,
            default_services,
            get_location,
            check_integrity,
            set_location,
            restart_app,
            list_trees,
            create_tree,
            delete_tree,
            list_persons,
            get_person,
            save_person,
            remove_person,
            export_genpak,
            import_genpak,
            list_residences,
            save_residence,
            delete_residence,
            geocode_address,
            map_tile,
            get_exchange_dir,
            set_exchange_dir,
            exchange_publish,
            exchange_list,
            sync_plan,
            sync_apply,
            save_text_file,
            import_preview,
            import_commit,
            write_excel_template,
            list_leads,
            list_tree_leads,
            save_lead,
            delete_lead,
            list_questions,
            save_question,
            delete_question,
            list_log,
            save_log,
            delete_log,
            list_review,
            save_review,
            delete_review,
            seed_review,
            list_comments,
            save_comment,
            delete_comment,
            list_facts,
            save_event,
            delete_event,
            save_marriage,
            list_sources,
            save_source,
            delete_source,
            get_family,
            link_relative,
            unlink_relative,
            update_marriage,
            list_media,
            suggest_file,
            add_media,
            update_media,
            delete_media,
            media_preview,
            open_media
        ])
        .run(tauri::generate_context!())
        .expect("błąd uruchamiania aplikacji Genea");
}
