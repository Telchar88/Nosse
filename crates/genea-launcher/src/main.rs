// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Program startowy Genei (port `tools\Uruchamiacz` z wersji C#). Leży w katalogu instalacji pod DWIEMA nazwami:
//! `Genea.exe` uruchamia Geneę, `GeneaFoto.exe` — Geneę Foto (rozpoznaje to po własnej nazwie pliku). Kolejno:
//!  1. czeka, aż poprzednia kopia programu się zamknie (`--czekaj=PID`, po „Uruchom ponownie” w oknie aktualizacji);
//!  2. przełącza na wersję OCZEKUJĄCĄ (przygotowaną przez aktualizację), zapamiętując poprzednią;
//!  3. gdy bieżąca wersja przy ostatnim uruchomieniu NIE doszła do głównego okna — proponuje powrót do poprzedniej;
//!  4. uruchamia `wersje/<bieżąca>/<program>` z przekazanymi parametrami (+ `--wycofano=X` po powrocie).
//!
//! Decyzje podejmują czyste funkcje z `genea_update::layout` (przetestowane); tu jest tylko obsługa systemu.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

use genea_update::layout::{apply_rollback, count_attempt, plan_launch};
use genea_update::{Layout, Program};

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            message("Genea", &format!("Nie udało się ustalić położenia programu: {e}"), false);
            return 2;
        }
    };
    let program = Program::from_launcher_name(&exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    let title = program.title();
    let root: PathBuf = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let layout = Layout { root };
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(pid) = args.iter().find_map(|a| a.strip_prefix("--czekaj=")).and_then(|p| p.parse::<u32>().ok()) {
        wait_for_process(pid);
    }

    let present = |v: &str| layout.exe_of(v, program).is_file();
    let plan = plan_launch(layout.state(), present, layout.installed().into_iter().next());
    let mut st = plan.state;
    let mut rolled_back = None;
    if let Some((cur, prev)) = plan.ask_rollback {
        let text = format!(
            "Poprzednie uruchomienie wersji {cur} nie zakończyło się poprawnie (program nie otworzył głównego okna).\n\n\
             Wrócić do poprzedniej wersji {prev}?\n\n\
             Twoje dane zostają bez zmian — przed aktualizacją zrobiono kopię bazy (plik „…_przed_aktualizacja_{cur}.sqlite”).\n\n\
             • Tak — uruchom wersję {prev} (zalecane).\n• Nie — spróbuj jeszcze raz wersję {cur}."
        );
        rolled_back = apply_rollback(&mut st, message(title, &text, true));
    }
    count_attempt(&mut st);
    if let Err(e) = st.save(&layout.root) {
        // brak zapisu stanu nie może zablokować startu — najwyżej nie zadziała licznik prób
        eprintln!("stan.txt: {e}");
    }

    let target = layout.exe_of(&st.current, program);
    if st.current.is_empty() || !target.is_file() {
        message(
            title,
            &format!(
                "Nie znaleziono zainstalowanej wersji programu w katalogu:\n{}\n\nZainstaluj program ponownie. Dane (baza, zdjęcia, dokumenty) nie są w tym katalogu i zostają nietknięte.",
                layout.versions().display()
            ),
            false,
        );
        return 1;
    }
    let mut pass: Vec<String> = args.into_iter().filter(|a| !a.starts_with("--czekaj=")).collect();
    if let Some(v) = rolled_back {
        pass.push(format!("--wycofano={v}"));
    }
    let mut cmd = std::process::Command::new(&target);
    cmd.args(&pass);
    if let Some(dir) = target.parent() {
        cmd.current_dir(dir);
    }
    match cmd.spawn() {
        Ok(_) => 0,
        Err(e) => {
            message(title, &format!("Nie udało się uruchomić programu:\n\n{e}"), false);
            2
        }
    }
}

/// Po „uruchom ponownie” stara kopia jeszcze się zamyka — czekamy (najwyżej minutę).
#[cfg(windows)]
fn wait_for_process(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, 60_000);
            let _ = CloseHandle(h);
        }
    }
}

#[cfg(not(windows))]
fn wait_for_process(pid: u32) {
    let proc = std::path::PathBuf::from(format!("/proc/{pid}"));
    for _ in 0..600 {
        if !proc.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Okno komunikatu; `yes_no` = pytanie (zwraca true dla „Tak”).
#[cfg(windows)]
fn message(title: &str, text: &str, yes_no: bool) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_YESNO};
    let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (t, x) = (w(title), w(text));
    let style = if yes_no { MB_YESNO | MB_ICONWARNING } else { MB_OK | MB_ICONERROR };
    unsafe { MessageBoxW(None, PCWSTR(x.as_ptr()), PCWSTR(t.as_ptr()), style) == IDYES }
}

#[cfg(not(windows))]
fn message(title: &str, text: &str, yes_no: bool) -> bool {
    eprintln!("{title}: {text}");
    // bez okna nie pytamy: zostajemy przy bieżącej wersji
    let _ = yes_no;
    false
}
