// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Folder wymiany paczek między komputerami i porównywanie/scalanie z paczką.

use std::path::PathBuf;

use serde::Serialize;

use crate::backups::{backup_folder, backup_settings_of, local_now};
use crate::settings::{read_settings, settings_path};
use crate::transfer::ExportInfo;
use crate::{err, AppState, Res};
use genea_db::backup;

pub fn exchange_dir_of(state: &AppState) -> Option<PathBuf> {
    read_settings(state)["exchange_dir"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from)
}

#[tauri::command]
pub fn get_exchange_dir(state: tauri::State<AppState>) -> Option<String> {
    exchange_dir_of(&state).map(|p| p.display().to_string())
}

/// Ustawia folder wymiany (musi istnieć); pusty tekst wyłącza wymianę.
#[tauri::command]
pub fn set_exchange_dir(state: tauri::State<AppState>, path: String) -> Res<()> {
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
pub struct ExchangePack {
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
pub async fn exchange_publish(state: tauri::State<'_, AppState>) -> Res<ExportInfo> {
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
pub async fn exchange_list(state: tauri::State<'_, AppState>) -> Res<Vec<ExchangePack>> {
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

/// Porównuje bazę z paczką `.genpak` (bez zmian w bazie) i zwraca plan: liczby i różnice rekord po rekordzie.
#[tauri::command]
pub async fn sync_plan(state: tauri::State<'_, AppState>, path: String) -> Res<genea_sync::SyncPlan> {
    let db = state.db.lock().map_err(err)?;
    genea_sync::SyncSession::open(std::path::Path::new(&path)).map_err(err)?.plan(&db).map_err(err)
}

#[derive(Serialize)]
pub struct SyncOutcome {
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
pub async fn sync_apply(state: tauri::State<'_, AppState>, path: String, decisions: genea_sync::Decisions) -> Res<SyncOutcome> {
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
pub fn save_text_file(path: String, text: String) -> Res<()> {
    std::fs::write(path, text).map_err(err)
}
