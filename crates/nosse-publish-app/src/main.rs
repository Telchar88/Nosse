// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The owner's release window: the steps of `nosse_publish` behind buttons, with a live log.
//! It replaces the earlier C# publishing panel. Nothing goes to GitHub without the confirmation dialog in the window
//! (and the command itself also demands the tag the owner confirmed). The key's password lives only in memory.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nosse_publish as p;
use tauri::{Emitter, Manager};

struct AppState {
    root: Option<PathBuf>,
    busy: Arc<AtomicBool>,
}

type Res<T> = Result<T, String>;

fn root_of(st: &AppState) -> Res<PathBuf> {
    st.root.clone().ok_or_else(|| "Nie znaleziono katalogu projektu Nosse (uruchom panel z katalogu projektu albo z target\\…).".into())
}

/// The project directory: from the program's own location (target/release lies inside the project), else from the current directory.
fn find_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    exe.as_deref().and_then(Path::parent).and_then(p::find_root).or_else(|| std::env::current_dir().ok().and_then(|d| p::find_root(&d)))
}

#[tauri::command]
fn status(st: tauri::State<'_, AppState>) -> Res<p::Status> {
    p::status(&root_of(&st)?).map_err(|e| e.message)
}

#[tauri::command]
fn default_key() -> String {
    p::default_key().display().to_string()
}

#[tauri::command]
async fn check_key(path: String, password: String) -> Res<String> {
    tauri::async_runtime::spawn_blocking(move || p::check_key(Path::new(&path), &password).map_err(|e| e.message))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn check_apt_password(st: tauri::State<'_, AppState>, password: String) -> Res<()> {
    let root = root_of(&st)?;
    tauri::async_runtime::spawn_blocking(move || p::linux::check_password(&root, &password).map_err(|e| e.message))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn upload_plan(st: tauri::State<'_, AppState>) -> Res<p::UploadPlan> {
    let root = root_of(&st)?;
    tauri::async_runtime::spawn_blocking(move || p::upload_plan(&root).map_err(|e| e.message)).await.map_err(|e| e.to_string())?
}

/// Runs one step in the background and sends its output as `log` events. One step at a time.
/// `apt_password` given to "wydanie" = the release includes Linux.
/// `confirmed_tag` is required for "wgraj": the tag the owner saw in the plan and confirmed.
#[tauri::command]
async fn run_step(
    app: tauri::AppHandle,
    st: tauri::State<'_, AppState>,
    step: String,
    key: Option<String>,
    password: Option<String>,
    apt_password: Option<String>,
    confirmed_tag: Option<String>,
) -> Res<()> {
    let root = root_of(&st)?;
    if st.busy.swap(true, Ordering::SeqCst) {
        return Err("Trwa już inny krok — poczekaj na jego koniec.".into());
    }
    let busy = st.busy.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let log = |s: &str| {
            let _ = app.emit("log", s);
        };
        match step.as_str() {
            "programy" => p::build_programs(&root, &log),
            "instalator" => p::build_installer(&root, &log).map(|_| ()),
            "linux" => p::linux::build_package(&root, &log).map(|_| ()),
            "wydanie" => {
                let key = key.map(PathBuf::from).unwrap_or_else(p::default_key);
                let k = p::load_key(&key, password.as_deref().unwrap_or_default())?;
                if let Some(a) = &apt_password {
                    p::linux::check_password(&root, a)?; // before anything is replaced
                }
                p::make_release(&root, &k, apt_password.is_some(), &log)?;
                apt_password.map_or(Ok(()), |a| p::linux::sign_repository(&root, &a, &log).map(|_| ()))
            }
            "wgraj" => {
                let expected = p::workspace_version(&root).map(|v| p::tag(&v));
                if confirmed_tag.is_none() || confirmed_tag != expected {
                    return Err(p::Error { code: 2, message: "Wgranie wymaga potwierdzenia planu w oknie.".into() });
                }
                p::upload(&root, &log)?;
                p::verify_published(&root, &log)
            }
            "sprawdz" => p::verify_published(&root, &log),
            other => Err(p::Error { code: 1, message: format!("Nieznany krok: {other}") }),
        }
    })
    .await;
    busy.store(false, Ordering::SeqCst);
    res.map_err(|e| e.to_string())?.map_err(|e| e.message)
}

/// Opens the release notes in Notepad (creating them from a template first when missing).
#[tauri::command]
fn open_notes(st: tauri::State<'_, AppState>) -> Res<()> {
    let path = p::ensure_notes(&root_of(&st)?).map_err(|e| e.message)?;
    open_with(if cfg!(windows) { "notepad.exe" } else { "xdg-open" }, &path)
}

/// Shows a directory in the file manager.
#[tauri::command]
fn open_folder(path: String) -> Res<()> {
    let p = PathBuf::from(path);
    if !p.is_dir() {
        return Err(format!("Nie ma katalogu {}", p.display()));
    }
    open_with(if cfg!(windows) { "explorer.exe" } else { "xdg-open" }, &p)
}

fn open_with(program: &str, path: &Path) -> Res<()> {
    std::process::Command::new(program).arg(path).spawn().map(|_| ()).map_err(|e| format!("{program}: {e}"))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            app.manage(AppState { root: find_root(), busy: Arc::new(AtomicBool::new(false)) });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            status,
            default_key,
            check_key,
            check_apt_password,
            upload_plan,
            run_step,
            open_notes,
            open_folder
        ])
        .run(tauri::generate_context!())
        .expect("błąd uruchamiania panelu publikacji");
}
