// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Eksport i import całych danych: GEDCOM, kopia drzewa ZIP, paczka `.genpak`.

use std::path::PathBuf;

use genea_db::Db;
use serde::Serialize;
use uuid::Uuid;

use crate::backups::local_now;
use crate::{err, AppState, Res};

/// Eksport drzewa do GEDCOM 5.5.1 (UTF-8 z BOM, CRLF). Zwraca liczbę zapisanych osób.
#[tauri::command]
pub async fn export_gedcom(state: tauri::State<'_, AppState>, tree_id: Uuid, path: String) -> Res<usize> {
    let db = state.db.lock().map_err(err)?;
    let tree = db.list_trees().map_err(err)?.into_iter().find(|t| t.id == tree_id).ok_or("Nie ma takiego drzewa.")?;
    let text = genea_import::export_gedcom(&db, &tree).map_err(err)?;
    std::fs::write(&path, text.as_bytes()).map_err(|e| format!("Nie można zapisać pliku: {e}"))?;
    Ok(text.matches(" INDI\r\n").count())
}

#[derive(Serialize)]
pub struct TreeZipInfo {
    persons: usize,
    relationships: usize,
    files: u64,
    megabytes: f64,
    missing: Vec<String>,
}

/// Kopia jednego drzewa do pliku ZIP (dane + pliki osób).
#[tauri::command]
pub async fn export_tree_zip(state: tauri::State<'_, AppState>, tree_id: Uuid, path: String) -> Res<TreeZipInfo> {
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
pub async fn tree_zip_name(path: String) -> Res<String> {
    genea_sync::read_tree_name(std::path::Path::new(&path)).map_err(err)
}

/// Odtwarza kopię jako NOWE drzewo; zwraca (id, nazwa, osoby, pliki).
#[tauri::command]
pub async fn import_tree_zip(state: tauri::State<'_, AppState>, path: String) -> Res<genea_sync::TreeImportReport> {
    let db = state.db.lock().map_err(err)?;
    genea_sync::import_tree(&db, &state.data_dir, std::path::Path::new(&path), None).map_err(err)
}

#[derive(Serialize)]
pub struct ExportInfo {
    pub files: u64,
    pub megabytes: f64,
    pub missing: Vec<String>,
    pub hash_mismatch: Vec<String>,
}

/// Zapisuje całą bazę z plikami do paczki `.genpak`.
#[tauri::command]
pub async fn export_genpak(state: tauri::State<'_, AppState>, path: String) -> Res<ExportInfo> {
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
pub async fn import_genpak(state: tauri::State<'_, AppState>, path: String) -> Res<u64> {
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
