// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Ustawienia programu, presety retuszu i informacje o programie.

use std::path::Path;

use nosse_photo_core::imageio;
use nosse_photo_core::settings::RetouchSettings;
use serde::Serialize;
use tauri_plugin_opener::OpenerExt;

use crate::{err, AppState, Res};

pub fn read_json(path: &Path) -> serde_json::Value {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(serde_json::Value::Null)
}

pub fn write_json(path: &Path, v: &serde_json::Value) -> Res<()> {
    let bytes = serde_json::to_vec_pretty(v).map_err(err)?;
    imageio::write_atomic(path, &bytes).map_err(err)
}

#[tauri::command]
pub fn get_settings(state: tauri::State<AppState>) -> serde_json::Value {
    read_json(&state.app_dir.join("ustawienia.json"))
}

#[tauri::command]
pub fn set_settings(state: tauri::State<AppState>, value: serde_json::Value) -> Res<()> {
    write_json(&state.app_dir.join("ustawienia.json"), &value)
}

/// Built-in presets + ones saved by the user (those with the same name replace the built-in ones on read).
#[tauri::command]
pub fn builtin_presets() -> Vec<RetouchSettings> {
    RetouchSettings::built_in()
}

#[tauri::command]
pub fn get_presets(state: tauri::State<AppState>) -> Vec<RetouchSettings> {
    let mut list = RetouchSettings::built_in();
    if let Ok(user) = serde_json::from_value::<Vec<RetouchSettings>>(read_json(&state.app_dir.join("presety.json"))) {
        for p in user {
            list.retain(|x| !x.name.eq_ignore_ascii_case(&p.name));
            list.push(p);
        }
    }
    list
}

/// Saves only presets outside the built-in ones (an entry named like a built-in one would be lost).
#[tauri::command]
pub fn save_user_presets(state: tauri::State<AppState>, presets: Vec<RetouchSettings>) -> Res<()> {
    let built: Vec<String> = RetouchSettings::built_in().into_iter().map(|p| p.name.to_lowercase()).collect();
    let user: Vec<&RetouchSettings> = presets.iter().filter(|p| !built.contains(&p.name.to_lowercase())).collect();
    write_json(&state.app_dir.join("presety.json"), &serde_json::to_value(user).map_err(err)?)
}

#[derive(Serialize)]
pub struct Info {
    version: &'static str,
    app_dir: String,
}

/// The program's page in the given language; the website speaks these three, any other language gets the English page.
fn site_url(lang: &str) -> String {
    let lang = if ["pl", "en", "de"].contains(&lang) { lang } else { "en" };
    format!("https://www.nogrod.eu/{lang}/warsztat.html")
}

/// Opens the program's page in the default browser. The window passes only the language, never an address.
#[tauri::command]
pub fn open_site<R: tauri::Runtime>(app: tauri::AppHandle<R>, lang: String) -> Res<()> {
    app.opener().open_url(site_url(&lang), None::<&str>).map_err(err)
}

#[tauri::command]
pub fn info(state: tauri::State<AppState>) -> Info {
    Info { version: env!("CARGO_PKG_VERSION"), app_dir: state.app_dir.to_string_lossy().to_string() }
}

#[cfg(test)]
mod tests {
    use super::site_url;

    #[test]
    fn strona_programu_tylko_w_znanych_jezykach() {
        assert_eq!(site_url("pl"), "https://www.nogrod.eu/pl/warsztat.html");
        assert_eq!(site_url("de"), "https://www.nogrod.eu/de/warsztat.html");
        assert_eq!(site_url("../x"), "https://www.nogrod.eu/en/warsztat.html");
    }
}
