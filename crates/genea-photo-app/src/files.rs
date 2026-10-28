// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Pliki i katalogi: lista obrazów w katalogu, miniatury.

use std::path::Path;

use genea_photo_core::imageio;
use serde::Serialize;
use tauri::ipc::Response;

use crate::{err, jpeg_bytes, session, Res};

#[derive(Serialize)]
pub struct FileEntry {
    name: String,
    path: String,
    size: u64,
}

/// Obrazy z katalogu (bez podkatalogów) w porządku naturalnym.
#[tauri::command]
pub fn list_dir(dir: String) -> Res<Vec<FileEntry>> {
    let rd = std::fs::read_dir(&dir).map_err(|e| format!("Nie można odczytać katalogu: {e}"))?;
    let mut v: Vec<FileEntry> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter(|e| imageio::is_image_path(&e.path()))
        .map(|e| FileEntry {
            name: e.file_name().to_string_lossy().to_string(),
            path: e.path().to_string_lossy().to_string(),
            size: e.metadata().map(|m| m.len()).unwrap_or(0),
        })
        .collect();
    v.sort_by(|a, b| session::natural_cmp(&a.name, &b.name));
    Ok(v)
}

/// Miniatura pliku do listy (JPEG, dłuższy bok 84 px). Dekoduje cały plik, więc UI woła to leniwie i po kilka naraz.
#[tauri::command]
pub async fn thumbnail(path: String) -> Res<Response> {
    tauri::async_runtime::spawn_blocking(move || -> Res<Response> {
        let img = imageio::load(Path::new(&path)).map_err(err)?;
        Ok(Response::new(jpeg_bytes(&img.downscaled(84), 80)?))
    })
    .await
    .map_err(err)?
}
