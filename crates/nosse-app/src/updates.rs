// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Nosse updates (the logic is in `nosse-update`; here: commands for the window, the database backup before installing, start confirmation).
//! The order when installing (priority: data): a database backup with the suffix `przed_aktualizacja_<x>` (rotation will not delete it)
//! and a settings backup → downloading and checking the package → preparing `wersje/<x>`. Without a successful database backup the install STOPS,
//! unless the user confirms working without a backup twice (the window asks, the default is "No").

use nosse_core::AppError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nosse_db::backup::{self, BackupSettings};
use nosse_update::service::{self, Channel, CheckResult, UpdateSettings};
use nosse_update::{install, Layout, Manifest, Program};
use serde::Serialize;
use tauri::{Emitter, Manager};

use crate::backups::{backup_folder, local_now};
use crate::settings::read_settings_at;
use crate::{err, AppState, Res};

#[derive(Default)]
pub struct Updates {
    pub manifest: Mutex<Option<Manifest>>,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Serialize)]
pub struct StartupInfo {
    /// The database was opened by a newer version of the program (a description to show).
    pub db_newer: Option<String>,
    /// The program went back to the previous version after a failed start of a newer one.
    pub rolled_back: Option<String>,
    pub installed: bool,
}

#[derive(Serialize, Clone)]
struct Progress {
    done: u64,
    total: u64,
}

fn today() -> String {
    local_now().format("%Y-%m-%d").to_string()
}

/// Called by the window AFTER the main view is displayed: this version works (the launcher stops counting failed attempts).
#[tauri::command]
pub fn update_startup(state: tauri::State<AppState>) -> StartupInfo {
    let layout = Layout::current();
    if let Some(l) = &layout {
        let _ = install::confirm_startup(l, env!("CARGO_PKG_VERSION"));
    }
    StartupInfo { db_newer: state.db_newer.clone(), rolled_back: state.rolled_back.clone(), installed: layout.is_some() }
}

#[tauri::command]
pub fn update_settings(state: tauri::State<AppState>) -> UpdateSettings {
    UpdateSettings::load(&state.default_dir)
}

#[tauri::command]
pub fn update_set_auto(state: tauri::State<AppState>, auto: bool) -> Res<()> {
    let mut s = UpdateSettings::load(&state.default_dir);
    s.auto_check = auto;
    s.save(&state.default_dir).map_err(AppError::from)
}

#[tauri::command]
pub fn update_skip(state: tauri::State<AppState>, version: String) -> Res<()> {
    let mut s = UpdateSettings::load(&state.default_dir);
    s.skipped = version;
    s.save(&state.default_dir).map_err(AppError::from)
}

/// `force` = from the menu (errors are shown). Without `force` (at startup): at most once a day, errors silently → None.
#[tauri::command]
pub async fn update_check(state: tauri::State<'_, AppState>, force: bool) -> Res<Option<CheckResult>> {
    let mut s = UpdateSettings::load(&state.default_dir);
    if !force && !s.due(&today()) {
        return Ok(None);
    }
    if !force && Channel::current() == Channel::Repository {
        return Ok(None); // the system's own update manager announces new versions
    }
    s.last_check = today();
    let _ = s.save(&state.default_dir);
    let res = tauri::async_runtime::spawn_blocking(move || service::check(env!("CARGO_PKG_VERSION"), &s, Layout::current().as_ref()))
        .await
        .map_err(err)?;
    match res {
        Ok((r, m)) => {
            *state.updates.manifest.lock().map_err(err)? = Some(m);
            Ok(Some(r))
        }
        Err(e) if force => Err(AppError::from(e)),
        Err(_) => Ok(None),
    }
}

#[derive(Serialize)]
pub struct InstallReport {
    pub backup: Option<String>,
    pub settings_copied: usize,
}

/// The database and settings backup, then downloading and preparing the new version (progress: the `update-progress` event).
/// A backup error starts with "KOPIA:" — the window then asks twice whether to install without a backup (`without_backup`).
#[tauri::command]
pub async fn update_install<R: tauri::Runtime>(app: tauri::AppHandle<R>, without_backup: bool) -> Res<InstallReport> {
    let state = app.state::<AppState>();
    let layout = Layout::current().ok_or(AppError::code("upd.notInstalled"))?;
    let m = state.updates.manifest.lock().map_err(err)?.clone().ok_or(AppError::code("upd.checkFirst"))?;
    let suffix = backup::update_suffix(&m.wersja);
    let bsettings: BackupSettings = serde_json::from_value(read_settings_at(&state.db_dir)["backup"].clone()).unwrap_or_default();
    let folder = backup_folder(&state.db_dir, &bsettings);
    let backup_res = {
        let db = state.db.lock().map_err(err)?;
        backup::run(&db, &folder, Some(&suffix), &bsettings, local_now())
    };
    let backup = match backup_res {
        Ok(p) => Some(p.display().to_string()),
        Err(e) if !without_backup => return Err(AppError::code("upd.backupFailed").with("err", e)),
        Err(_) => None,
    };
    let settings_copied =
        service::copy_settings(&[&state.default_dir, &state.db_dir], &folder.join(format!("ustawienia_{suffix}"))).unwrap_or(0);
    let cancel = state.updates.cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut last = 0u64;
        service::prepare(&layout, &m, &cancel, |done, total| {
            // about every 1 MB, so as not to flood the window with events
            if done - last >= 1 << 20 || done == total {
                last = done;
                let _ = app2.emit("update-progress", Progress { done, total });
            }
        })
    })
    .await
    .map_err(err)??;
    Ok(InstallReport { backup, settings_copied })
}

#[tauri::command]
pub fn update_cancel(state: tauri::State<AppState>) {
    state.updates.cancel.store(true, Ordering::Relaxed);
}

/// Closing the program (e.g. after refusing to work on a database from a newer version).
#[tauri::command]
pub fn quit_app<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    app.exit(0);
}

/// Closes the program and starts the launcher, which activates the new version.
#[tauri::command]
pub fn update_restart<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Res<()> {
    let layout = Layout::current().ok_or(AppError::code("upd.noInstall"))?;
    let pass: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("--wycofano=")).collect();
    install::restart_via_launcher(&layout, Program::Nosse, &pass)?;
    app.exit(0);
    Ok(())
}
