// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Serwisy internetowe do wyszukiwania osób i ich edycja.

use serde::Serialize;
use tauri_plugin_opener::OpenerExt;

use crate::settings::{read_settings, write_settings};
use crate::{err, AppState, Res};

use genea_core::services::{self, SearchService};

#[tauri::command]
pub fn get_services(state: tauri::State<AppState>) -> Res<Vec<SearchService>> {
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
pub fn save_services(state: tauri::State<AppState>, list: Vec<SearchService>) -> Res<()> {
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
pub fn default_services() -> Vec<SearchService> {
    services::defaults()
}

#[derive(serde::Deserialize)]
pub struct SearchInput {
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
pub struct SearchLink {
    name: String,
    url: String,
}

/// Adresy do otwarcia: włączone serwisy danej kategorii ("search" albo "grave") z wstawionymi danymi osoby.
/// Kod Geneteki wynika z województwa; bez znanego województwa pole `{wg}` dostaje domyślne (małopolskie).
#[tauri::command]
pub fn search_links(state: tauri::State<AppState>, category: String, query: SearchInput) -> Res<Vec<SearchLink>> {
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
pub fn open_url<R: tauri::Runtime>(app: tauri::AppHandle<R>, url: String) -> Res<()> {
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return Err("Dozwolone są tylko adresy http i https.".into());
    }
    app.opener().open_url(u, None::<&str>).map_err(err)
}
