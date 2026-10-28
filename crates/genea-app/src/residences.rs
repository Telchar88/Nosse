// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Miejsca zamieszkania, geokodowanie i kafelki mapy.

use base64::Engine;
use genea_core::{extract_year, Residence};
use genea_geo::GeoHit;
use uuid::Uuid;

use crate::{err, AppState, Res};

#[tauri::command]
pub fn list_residences(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<Residence>> {
    state.db.lock().map_err(err)?.list_residences(person_id).map_err(err)
}

#[tauri::command]
pub fn save_residence(state: tauri::State<AppState>, mut residence: Residence) -> Res<()> {
    if residence.city.trim().is_empty() && residence.street.trim().is_empty() {
        return Err("Podaj miejscowość lub ulicę.".into());
    }
    if residence.latitude.is_some_and(|v| !(-90.0..=90.0).contains(&v))
        || residence.longitude.is_some_and(|v| !(-180.0..=180.0).contains(&v))
    {
        return Err("Współrzędne poza zakresem (szerokość −90…90, długość −180…180).".into());
    }
    // Years for sorting/the map are derived from the dates when they have a year; otherwise what was there stays (e.g. from the migration).
    if let Some(y) = extract_year(&residence.date_from) {
        residence.year_from = Some(y);
    }
    if let Some(y) = extract_year(&residence.date_to) {
        residence.year_to = Some(y);
    }
    state.db.lock().map_err(err)?.save_residence(&residence).map_err(err)
}

#[tauri::command]
pub fn delete_residence(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_residence(id).map_err(err)
}

/// Looks up an address's coordinates in Nominatim (OpenStreetMap).
#[tauri::command]
pub async fn geocode_address(street: String, house_number: String, city: String, region: String, country: String) -> Res<Vec<GeoHit>> {
    let q = genea_geo::build_query(&street, &house_number, &city, &region, &country);
    genea_geo::geocode(&q).map_err(err)
}

/// A map tile as a `data:` address (fetched by the program, with a cache on disk).
#[tauri::command]
pub async fn map_tile(state: tauri::State<'_, AppState>, z: u32, x: u32, y: u32) -> Res<String> {
    let bytes = genea_geo::tile_cached(&state.data_dir.join("cache").join("tiles"), z, x, y).map_err(err)?;
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}
