// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! People: list, save, delete, merging duplicates.

use nosse_core::AppError;
use std::path::PathBuf;

use nosse_core::{extract_year, folders, Person};
use serde::Serialize;
use uuid::Uuid;

use crate::backups::{backup_folder, backup_settings_of, local_now};
use crate::{err, AppState, Res};
use nosse_db::backup;

#[derive(Serialize)]
pub struct SaveResult {
    person: Person,
    /// Warnings to show the user (e.g. a failed folder move).
    warnings: Vec<String>,
}

#[tauri::command]
pub fn list_persons(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<Person>> {
    state.db.lock().map_err(err)?.list_persons(tree_id).map_err(err)
}

#[tauri::command]
pub fn possible_duplicates(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<nosse_db::DupGroup>> {
    state.db.lock().map_err(err)?.possible_duplicates(tree_id).map_err(err)
}

/// An exact merge preview (the whole operation is run and rolled back): changes nothing in the database.
#[tauri::command]
pub fn merge_preview(state: tauri::State<AppState>, keep: Uuid, remove: Uuid) -> Res<nosse_db::MergeReport> {
    state.db.lock().map_err(err)?.merge_persons(keep, remove, true).map_err(err)
}

/// Merges the `removes` records into `keep` (IRREVERSIBLE for the user). First a manual database backup is made with the suffix
/// "przed_scalaniem" (rotation does not touch it); without a successful backup the merge does NOT happen.
#[tauri::command]
pub async fn merge_persons(state: tauri::State<'_, AppState>, keep: Uuid, removes: Vec<Uuid>) -> Res<Vec<nosse_db::MergeReport>> {
    let settings = backup_settings_of(&state);
    let folder = backup_folder(&state.db_dir, &settings);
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
pub fn parent_names(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<nosse_db::ParentNames>> {
    state.db.lock().map_err(err)?.parent_names(tree_id).map_err(err)
}

#[tauri::command]
pub fn get_person(state: tauri::State<AppState>, id: Uuid) -> Res<Option<Person>> {
    state.db.lock().map_err(err)?.get_person(id).map_err(err)
}

/// Saves a person. A new person gets a folder in the tree `tree_id`; when the
/// surname/first name/year changes, the person's folders are moved in all their trees.
#[tauri::command]
pub fn save_person(state: tauri::State<AppState>, tree_id: Uuid, mut person: Person, is_new: bool) -> Res<SaveResult> {
    if person.first_name.trim().is_empty() && person.last_name.trim().is_empty() {
        return Err(AppError::code("person.needName"));
    }
    person.birth_year = extract_year(&person.birth_date).or(person.birth_year);
    let db = state.db.lock().map_err(err)?;
    let mut warnings = Vec::new();

    if is_new {
        db.insert_person(&person).map_err(err)?;
        let tree = db.list_trees().map_err(err)?.into_iter().find(|t| t.id == tree_id).ok_or(AppError::code("tree.missing"))?;
        let rel = match db.create_person_folder(
            &state.data_dir,
            &tree.folder,
            &person.first_name,
            &person.last_name,
            person.birth_year,
            person.id,
        ) {
            Ok(rel) => rel,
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
            let base = folders::to_db_path(&PathBuf::from(&tree.folder).join(folders::person_relative_path(
                &person.first_name,
                &person.last_name,
                person.birth_year,
            )));
            let new_rel = match folders::matching_variant(&old_rel, &base) {
                Some(same) => same, // still the right name (at most a different letter case)
                None => db.free_person_folder(&base, person.id).map_err(err)?,
            };
            if new_rel == old_rel {
                continue;
            }
            let case_only = new_rel.to_lowercase() == old_rel.to_lowercase();
            if !case_only && state.data_dir.join(&new_rel).exists() {
                warnings.push(format!("Folder „{new_rel}” już istnieje; folder osoby w drzewie „{}” zostaje pod starą nazwą.", tree.name));
                continue;
            }
            if let Err(e) = db.move_person_folder(&state.data_dir, tree.id, person.id, &old_rel, &new_rel) {
                warnings.push(format!("Folder osoby w drzewie „{}” zostaje bez zmian: {e}", tree.name));
            }
        }
    }
    Ok(SaveResult { person, warnings })
}

/// Removes a person from a tree (a full removal only when they are in no other tree).
/// Returns `true` when the person was deleted, `false` when only detached.
#[tauri::command]
pub fn remove_person(state: tauri::State<AppState>, tree_id: Uuid, person_id: Uuid) -> Res<bool> {
    state.db.lock().map_err(err)?.remove_person_from_tree(tree_id, person_id).map_err(err)
}
