// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Importing people from GEDCOM and Excel (preview, save, template).

use genea_core::AppError;
use std::path::PathBuf;

use genea_core::Person;
use serde::Serialize;
use uuid::Uuid;

use crate::{err, AppState, Res};

#[derive(Serialize)]
pub struct PreviewRow {
    index: usize,
    name: String,
    born: String,
    died: String,
    gender: String,
    occupation: String,
    places: usize,
    /// GEDCOM: a person with this identifier is already in the tree; Excel: the same person (surname, first name, birth year).
    exists: bool,
}

#[derive(Serialize)]
pub struct ImportPreview {
    rows: Vec<PreviewRow>,
    families: usize,
    warnings: Vec<String>,
    encoding: String,
}

#[derive(Serialize)]
pub struct ImportOutcome {
    tree_id: Uuid,
    added: usize,
    skipped_existing: usize,
    spouse_links: usize,
    child_links: usize,
    warnings: Vec<String>,
}

pub fn load_source(path: &str, kind: &str) -> Res<(genea_import::ImportSource, String)> {
    match kind {
        "gedcom" => {
            let bytes = std::fs::read(path).map_err(|e| format!("Nie można odczytać pliku: {e}"))?;
            let (text, enc) = genea_import::decode_text(&bytes);
            Ok((genea_import::parse_gedcom(&text), enc.to_string()))
        }
        "excel" => Ok((genea_import::read_xlsx(std::path::Path::new(path)).map_err(err)?, "xlsx".into())),
        _ => Err(AppError::code("import.unknownKind")),
    }
}

/// Reads the file and returns a preview (no database write).
#[tauri::command]
pub async fn import_preview(state: tauri::State<'_, AppState>, path: String, kind: String, tree_id: Option<Uuid>) -> Res<ImportPreview> {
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

/// Saves the selected people to an existing tree or a new one (`new_tree_name`), in a single transaction.
#[tauri::command]
pub async fn import_commit(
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

/// Writes an empty Excel template to fill in.
#[tauri::command]
pub fn write_excel_template(path: String) -> Res<()> {
    let mut p = PathBuf::from(path);
    if p.extension().is_none() {
        p.set_extension("xlsx");
    }
    genea_import::write_template(&p).map_err(err)
}
