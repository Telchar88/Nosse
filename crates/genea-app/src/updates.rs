// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Aktualizacje Genei (logika w `genea-update`; tu: polecenia dla okna, kopia bazy przed instalacją, potwierdzenie startu).
//! Kolejność przy instalacji (priorytet: dane): kopia bazy z dopiskiem `przed_aktualizacja_<x>` (rotacja jej nie usunie)
//! oraz kopia ustawień → pobranie i kontrola paczki → przygotowanie `wersje/<x>`. Bez udanej kopii bazy instalacja STAJE,
//! chyba że użytkownik dwa razy potwierdzi pracę bez kopii (okno pyta, domyślnie „Nie”).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use genea_db::backup::{self, BackupSettings};
use genea_update::service::{self, CheckResult, UpdateSettings};
use genea_update::{install, Layout, Manifest, Program};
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
    /// Baza była otwierana nowszą wersją programu (opis do pokazania).
    pub db_newer: Option<String>,
    /// Program wrócił do poprzedniej wersji po nieudanym starcie nowszej.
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

/// Wołane przez okno PO wyświetleniu głównego widoku: ta wersja działa (program startowy przestaje liczyć nieudane próby).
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
    s.save(&state.default_dir)
}

#[tauri::command]
pub fn update_skip(state: tauri::State<AppState>, version: String) -> Res<()> {
    let mut s = UpdateSettings::load(&state.default_dir);
    s.skipped = version;
    s.save(&state.default_dir)
}

/// `force` = z menu (błędy są pokazywane). Bez `force` (przy starcie): najwyżej raz na dobę, błędy po cichu → None.
#[tauri::command]
pub async fn update_check(state: tauri::State<'_, AppState>, force: bool) -> Res<Option<CheckResult>> {
    let mut s = UpdateSettings::load(&state.default_dir);
    if !force && !s.due(&today()) {
        return Ok(None);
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
        Err(e) if force => Err(e),
        Err(_) => Ok(None),
    }
}

#[derive(Serialize)]
pub struct InstallReport {
    pub backup: Option<String>,
    pub settings_copied: usize,
}

/// Kopia bazy i ustawień, potem pobranie i przygotowanie nowej wersji (postęp: zdarzenie `update-progress`).
/// Błąd kopii zaczyna się od „KOPIA:” — okno pyta wtedy dwa razy, czy instalować bez kopii (`without_backup`).
#[tauri::command]
pub async fn update_install<R: tauri::Runtime>(app: tauri::AppHandle<R>, without_backup: bool) -> Res<InstallReport> {
    let state = app.state::<AppState>();
    let layout =
        Layout::current().ok_or("Ten program nie został zainstalowany instalatorem — aktualizację pobierz i zainstaluj ręcznie.")?;
    let m = state.updates.manifest.lock().map_err(err)?.clone().ok_or("Najpierw sprawdź dostępność aktualizacji.")?;
    let suffix = format!("przed_aktualizacja_{}", m.wersja);
    let bsettings: BackupSettings = serde_json::from_value(read_settings_at(&state.data_dir)["backup"].clone()).unwrap_or_default();
    let folder = backup_folder(&state.data_dir, &bsettings);
    let backup_res = {
        let db = state.db.lock().map_err(err)?;
        backup::run(&db, &folder, Some(&suffix), &bsettings, local_now())
    };
    let backup = match backup_res {
        Ok(p) => Some(p.display().to_string()),
        Err(e) if !without_backup => return Err(format!("KOPIA: Nie udało się zrobić kopii bazy przed aktualizacją: {e}")),
        Err(_) => None,
    };
    let settings_copied =
        service::copy_settings(&[&state.default_dir, &state.data_dir], &folder.join(format!("ustawienia_{suffix}"))).unwrap_or(0);
    let cancel = state.updates.cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut last = 0u64;
        service::prepare(&layout, &m, &cancel, |done, total| {
            // co ~1 MB, żeby nie zasypać okna zdarzeniami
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

/// Zamknięcie programu (np. po odmowie pracy na bazie z nowszej wersji).
#[tauri::command]
pub fn quit_app<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    app.exit(0);
}

/// Zamyka program i uruchamia program startowy, który włączy nową wersję.
#[tauri::command]
pub fn update_restart<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Res<()> {
    let layout = Layout::current().ok_or("Brak instalacji.")?;
    let pass: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("--wycofano=")).collect();
    install::restart_via_launcher(&layout, Program::Genea, &pass)?;
    app.exit(0);
    Ok(())
}
