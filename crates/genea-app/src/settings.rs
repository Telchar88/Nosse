// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Reading and writing `settings.json` in the data directory.

use std::path::PathBuf;

use crate::{err, AppState, Res};

pub fn settings_path(state: &AppState) -> PathBuf {
    state.data_dir.join("settings.json")
}

pub fn read_settings_at(data_dir: &std::path::Path) -> serde_json::Value {
    std::fs::read_to_string(data_dir.join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

pub fn read_settings(state: &AppState) -> serde_json::Value {
    read_settings_at(&state.data_dir)
}

pub fn write_settings(state: &AppState, s: &serde_json::Value) -> Res<()> {
    std::fs::write(settings_path(state), serde_json::to_string_pretty(s).map_err(err)?).map_err(err)
}
