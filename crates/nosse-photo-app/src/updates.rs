// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Nosse Foto updates — the same flow as in Nosse (`nosse-app/src/updates.rs`): a backup of the database (shared with Nosse) with the suffix
//! `przed_aktualizacja_<x>` + a settings backup → downloading and checking the package → preparing `wersje/<x>`. One package contains both
//! applications, so updating from one prepares the other too.

use nosse_core::AppError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nosse_db::backup;
use nosse_update::service::{self, Channel, CheckResult, UpdateSettings};
use nosse_update::{install, Layout, Manifest, Program};
use serde::Serialize;
use tauri::{Emitter, Manager};

use crate::{err, link, AppState, Res};

#[derive(Default)]
pub struct Updates {
    pub manifest: Mutex<Option<Manifest>>,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Serialize)]
pub struct StartupInfo {
    pub db_newer: Option<String>,
    pub rolled_back: Option<String>,
    pub installed: bool,
}

#[derive(Serialize, Clone)]
struct Progress {
    done: u64,
    total: u64,
}

fn now() -> chrono::NaiveDateTime {
    chrono::Local::now().naive_local()
}

fn today() -> String {
    now().format("%Y-%m-%d").to_string()
}

/// Confirmation that this version started (after the window is shown). The warning about a database from a newer version is shown by the window
/// after connecting to the database (`LinkStatus`), because Nosse Foto opens the database only then.
#[tauri::command]
pub fn update_startup() -> StartupInfo {
    let layout = Layout::current();
    if let Some(l) = &layout {
        let _ = install::confirm_startup(l, env!("CARGO_PKG_VERSION"));
    }
    StartupInfo {
        db_newer: None,
        rolled_back: std::env::args().find_map(|a| a.strip_prefix("--wycofano=").map(String::from)),
        installed: layout.is_some(),
    }
}

#[tauri::command]
pub fn update_settings(state: tauri::State<AppState>) -> UpdateSettings {
    UpdateSettings::load(&state.app_dir)
}

#[tauri::command]
pub fn update_set_auto(state: tauri::State<AppState>, auto: bool) -> Res<()> {
    let mut s = UpdateSettings::load(&state.app_dir);
    s.auto_check = auto;
    s.save(&state.app_dir).map_err(AppError::from)
}

#[tauri::command]
pub fn update_skip(state: tauri::State<AppState>, version: String) -> Res<()> {
    let mut s = UpdateSettings::load(&state.app_dir);
    s.skipped = version;
    s.save(&state.app_dir).map_err(AppError::from)
}

#[tauri::command]
pub async fn update_check(state: tauri::State<'_, AppState>, force: bool) -> Res<Option<CheckResult>> {
    let mut s = UpdateSettings::load(&state.app_dir);
    if !force && !s.due(&today()) {
        return Ok(None);
    }
    if !force && Channel::current() == Channel::Repository {
        return Ok(None); // the system's own update manager announces new versions
    }
    s.last_check = today();
    let _ = s.save(&state.app_dir);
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

#[tauri::command]
pub async fn update_install<R: tauri::Runtime>(app: tauri::AppHandle<R>, without_backup: bool) -> Res<InstallReport> {
    let state = app.state::<AppState>();
    let layout = Layout::current().ok_or(AppError::code("upd.notInstalled"))?;
    let m = state.updates.manifest.lock().map_err(err)?.clone().ok_or(AppError::code("upd.checkFirst"))?;
    let suffix = backup::update_suffix(&m.wersja);
    // a backup of the SHARED database: through an open connection or by opening one for a moment
    let (_, db_dir) = link::nosse_dirs(&state.app_dir);
    let (bsettings, folder) = backup::settings_of_db_dir(&db_dir);
    let backup_res: Result<std::path::PathBuf, String> = {
        let mut guard = state.link.lock().map_err(err)?;
        if guard.is_none() {
            *guard = link::Link::open(&state.app_dir).ok();
        }
        match guard.as_ref() {
            Some(l) => backup::run(&l.db, &folder, Some(&suffix), &bsettings, now()).map_err(|e| e.to_string()),
            None => Err("baza Nosse jest niedostępna".into()),
        }
    };
    let backup = match backup_res {
        Ok(p) => Some(p.display().to_string()),
        Err(e) if !without_backup => return Err(AppError::code("upd.backupFailed").with("err", e)),
        Err(_) => None,
    };
    let settings_copied =
        service::copy_settings(&[&state.app_dir, &db_dir], &folder.join(format!("ustawienia_foto_{suffix}"))).unwrap_or(0);
    let cancel = state.updates.cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut last = 0u64;
        service::prepare(&layout, &m, &cancel, |done, total| {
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

#[tauri::command]
pub fn quit_app<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    app.exit(0);
}

#[tauri::command]
pub fn update_restart<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Res<()> {
    let layout = Layout::current().ok_or(AppError::code("upd.noInstall"))?;
    let pass: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("--wycofano=")).collect();
    install::restart_via_launcher(&layout, Program::Foto, &pass)?;
    app.exit(0);
    Ok(())
}
