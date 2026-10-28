// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Osoby: lista, zapis, usuwanie, scalanie duplikatów.

use std::path::PathBuf;

use genea_core::{extract_year, folders, Person};
use serde::Serialize;
use uuid::Uuid;

use crate::backups::{backup_folder, backup_settings_of, local_now};
use crate::{err, AppState, Res};
use genea_db::backup;

#[derive(Serialize)]
pub struct SaveResult {
    person: Person,
    /// Ostrzeżenia do pokazania użytkownikowi (np. nieudane przeniesienie folderu).
    warnings: Vec<String>,
}

#[tauri::command]
pub fn list_persons(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<Person>> {
    state.db.lock().map_err(err)?.list_persons(tree_id).map_err(err)
}

#[tauri::command]
pub fn possible_duplicates(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<genea_db::DupGroup>> {
    state.db.lock().map_err(err)?.possible_duplicates(tree_id).map_err(err)
}

/// Dokładny podgląd scalenia (cała operacja jest wykonywana i wycofywana): nic nie zmienia w bazie.
#[tauri::command]
pub fn merge_preview(state: tauri::State<AppState>, keep: Uuid, remove: Uuid) -> Res<genea_db::MergeReport> {
    state.db.lock().map_err(err)?.merge_persons(keep, remove, true).map_err(err)
}

/// Scala rekordy `removes` w `keep` (NIEODWRACALNE dla użytkownika). Najpierw powstaje ręczna kopia bazy z dopiskiem
/// „przed_scalaniem” (rotacja jej nie rusza); bez udanej kopii scalenie się NIE odbywa.
#[tauri::command]
pub async fn merge_persons(state: tauri::State<'_, AppState>, keep: Uuid, removes: Vec<Uuid>) -> Res<Vec<genea_db::MergeReport>> {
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

#[tauri::command]
pub fn parent_names(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<genea_db::ParentNames>> {
    state.db.lock().map_err(err)?.parent_names(tree_id).map_err(err)
}

#[tauri::command]
pub fn get_person(state: tauri::State<AppState>, id: Uuid) -> Res<Option<Person>> {
    state.db.lock().map_err(err)?.get_person(id).map_err(err)
}

/// Zapisuje osobę. Nowa osoba dostaje folder w drzewie `tree_id`; przy zmianie
/// nazwiska/imienia/roku foldery osoby są przenoszone we wszystkich jej drzewach.
#[tauri::command]
pub fn save_person(state: tauri::State<AppState>, tree_id: Uuid, mut person: Person, is_new: bool) -> Res<SaveResult> {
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
pub fn remove_person(state: tauri::State<AppState>, tree_id: Uuid, person_id: Uuid) -> Res<bool> {
    state.db.lock().map_err(err)?.remove_person_from_tree(tree_id, person_id).map_err(err)
}
