// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Downloading the package, preparing the new version's directory, confirming startup and cleaning up old versions.
//! The current version of the program is NOT touched — the launcher does the switch on the next start.

use std::io::Read;
#[cfg(feature = "net")]
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(feature = "net")]
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use crate::layout::{Layout, Program, VERSION_FILE};
#[cfg(feature = "net")]
use crate::manifest::url_allowed;
use crate::manifest::Manifest;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

#[cfg(feature = "net")]
/// Downloads the package to `dest` (via `dest.part`), enforcing the size and SHA-256 from the SIGNED manifest.
/// `progress(downloaded, total)`; `cancel` aborts. On any error the partial file is deleted.
pub fn download(m: &Manifest, dest: &Path, cancel: &AtomicBool, mut progress: impl FnMut(u64, u64)) -> Result<(), String> {
    if !url_allowed(&m.paczka) {
        return Err("Niedozwolony adres paczki.".into());
    }
    let part = dest.with_extension("part");
    let result = (|| -> Result<(), String> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(30))
            .timeout_read(std::time::Duration::from_secs(90))
            .build();
        let resp = agent.get(&m.paczka).call().map_err(|e| format!("Nie udało się pobrać paczki: {e}"))?;
        if !url_allowed(resp.get_url()) {
            return Err("Przekierowanie na niedozwolony adres — przerwano.".into());
        }
        let mut reader = resp.into_reader().take(m.rozmiar + 1);
        let mut file = std::fs::File::create(&part).map_err(|e| format!("Nie można zapisać paczki: {e}"))?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut got = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("anulowano".into());
            }
            let n = reader.read(&mut buf).map_err(|e| format!("Przerwane pobieranie: {e}"))?;
            if n == 0 {
                break;
            }
            got += n as u64;
            if got > m.rozmiar {
                return Err("Paczka jest większa, niż zapowiada opis — odrzucona.".into());
            }
            hasher.update(&buf[..n]);
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            progress(got, m.rozmiar);
        }
        file.flush().map_err(|e| e.to_string())?;
        drop(file);
        if got != m.rozmiar {
            return Err(format!("Paczka ma inny rozmiar ({got} B) niż zapowiada opis ({} B) — odrzucona.", m.rozmiar));
        }
        if !hex(&hasher.finalize()).eq_ignore_ascii_case(&m.sha256) {
            return Err("Suma kontrolna paczki się nie zgadza — paczka odrzucona.".into());
        }
        std::fs::rename(&part, dest).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Checks the SHA-256 of a file on disk (e.g. a package downloaded earlier).
pub fn file_matches(path: &Path, m: &Manifest) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    if f.metadata().map(|x| x.len()).unwrap_or(0) != m.rozmiar {
        return false;
    }
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => h.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    hex(&h.finalize()).eq_ignore_ascii_case(&m.sha256)
}

/// Unpacks the package into `wersje/<x>.tmp`, checks the contents (both programs + `wersja.txt` = the manifest's version),
/// moves it to `wersje/<x>` and writes `pending=x`. The current version is left untouched.
pub fn stage(layout: &Layout, m: &Manifest, zip_path: &Path) -> Result<PathBuf, String> {
    let mut st = layout.state();
    if m.wersja == st.current {
        return Err("Ta wersja jest już zainstalowana.".into());
    }
    std::fs::create_dir_all(layout.versions()).map_err(|e| e.to_string())?;
    let target = layout.version_dir(&m.wersja);
    let tmp = layout.versions().join(format!("{}.tmp", m.wersja));
    let _ = std::fs::remove_dir_all(&tmp);
    let res = (|| -> Result<(), String> {
        extract(zip_path, &tmp)?;
        let v = std::fs::read_to_string(tmp.join(VERSION_FILE))
            .map_err(|_| "Paczka nie zawiera pliku z numerem wersji — odrzucona.".to_string())?;
        if v.trim() != m.wersja {
            return Err(format!("Paczka zawiera wersję {} zamiast {} — odrzucona.", v.trim(), m.wersja));
        }
        for p in Program::ALL {
            if !tmp.join(p.exe()).is_file() {
                return Err(format!("W paczce brakuje programu {} — odrzucona.", p.exe()));
            }
        }
        if target.exists() {
            // a leftover from an earlier attempt (it is not the current version — checked above)
            std::fs::remove_dir_all(&target).map_err(|e| format!("Nie można usunąć starego katalogu {}: {e}", target.display()))?;
        }
        std::fs::rename(&tmp, &target).map_err(|e| format!("Nie można przygotować katalogu wersji: {e}"))
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    st.pending = m.wersja.clone();
    st.save(&layout.root).map_err(|e| format!("Nie można zapisać stanu instalacji: {e}"))?;
    Ok(target)
}

/// Unpacking guarded against paths escaping the directory (`../`, absolute paths).
pub fn extract(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("Paczka nie jest poprawnym archiwum ZIP: {e}"))?;
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        let rel = e
            .enclosed_name()
            .ok_or_else(|| format!("Niebezpieczna ścieżka w paczce: {}", e.name().map(|n| n.into_owned()).unwrap_or_default()))?;
        let out = dest.join(rel);
        if e.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mut w = std::fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        std::io::copy(&mut e, &mut w).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Called by the application AFTER the main window is shown: this version works. Cleans up old version directories
/// (the current, previous and pending ones stay; deletion errors — e.g. a file in use — are ignored).
pub fn confirm_startup(layout: &Layout, own_version: &str) -> Result<(), String> {
    let mut st = layout.state();
    if st.current == own_version && (!st.confirmed || st.attempts != 0) {
        st.confirmed = true;
        st.attempts = 0;
        st.save(&layout.root).map_err(|e| e.to_string())?;
    }
    if st.current == own_version {
        refresh_launchers(layout, own_version);
    }
    let keep = [st.current.as_str(), st.previous.as_str(), st.pending.as_str(), own_version];
    if let Ok(rd) = std::fs::read_dir(layout.versions()) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if e.path().is_dir() && !keep.contains(&name.as_str()) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    Ok(())
}

/// The launcher from the package (`genea-launcher[.exe]` in the version directory) goes into the installation directory under both names
/// when it differs. By then the launcher is no longer running (it started the application and exited), so the file can be replaced;
/// an error (e.g. a file in use) is ignored — we will try again on the next start.
pub fn refresh_launchers(layout: &Layout, version: &str) -> usize {
    let src = layout.version_dir(version).join(if cfg!(windows) { "genea-launcher.exe" } else { "genea-launcher" });
    let Ok(new) = std::fs::read(&src) else { return 0 };
    let mut n = 0;
    for p in Program::ALL {
        let dst = layout.launcher(p);
        if std::fs::read(&dst).map(|old| old == new).unwrap_or(false) {
            continue;
        }
        let tmp = dst.with_extension("nowy");
        if std::fs::write(&tmp, &new).is_ok() && std::fs::rename(&tmp, &dst).is_ok() {
            n += 1;
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    n
}

/// Starts the launcher, which waits for this instance to close (`--czekaj=PID`) and activates the new version.
/// The caller closes the application right after.
pub fn restart_via_launcher(layout: &Layout, p: Program, extra_args: &[String]) -> Result<(), String> {
    let launcher = layout.launcher(p);
    if !launcher.is_file() {
        return Err(format!("Nie znaleziono programu startowego {}.", launcher.display()));
    }
    let mut cmd = std::process::Command::new(&launcher);
    cmd.arg(format!("--czekaj={}", std::process::id())).args(extra_args).current_dir(&layout.root);
    cmd.spawn().map(|_| ()).map_err(|e| format!("Nie udało się uruchomić programu startowego: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::InstallState;
    use std::io::Write;

    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let f = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        for (n, data) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    fn manifest(v: &str) -> Manifest {
        Manifest {
            format: 2,
            program: "Genea".into(),
            wersja: v.into(),
            paczka: "https://x/p.zip".into(),
            rozmiar: 1,
            sha256: "0".repeat(64),
            zmiany: String::new(),
            data: String::new(),
        }
    }

    fn installed(root: &Path, v: &str) {
        let d = root.join("wersje").join(v);
        std::fs::create_dir_all(&d).unwrap();
        for p in Program::ALL {
            std::fs::write(d.join(p.exe()), v).unwrap();
        }
    }

    #[test]
    fn przygotowanie_wersji_zostawia_biezaca_i_ustawia_oczekujaca() {
        let d = tempfile::tempdir().unwrap();
        let layout = Layout { root: d.path().to_path_buf() };
        installed(d.path(), "2.0.1");
        InstallState { current: "2.0.1".into(), ..Default::default() }.save(d.path()).unwrap();
        let zip = d.path().join("p.zip");
        make_zip(
            &zip,
            &[("wersja.txt", b"2.0.2\n"), (Program::Genea.exe(), b"nowa"), (Program::Foto.exe(), b"nowa"), ("models/yunet.onnx", b"m")],
        );
        stage(&layout, &manifest("2.0.2"), &zip).unwrap();
        assert_eq!(std::fs::read(layout.exe_of("2.0.2", Program::Genea)).unwrap(), b"nowa");
        assert!(layout.version_dir("2.0.2").join("models/yunet.onnx").is_file());
        assert_eq!(std::fs::read(layout.exe_of("2.0.1", Program::Genea)).unwrap(), b"2.0.1", "bieżąca nietknięta");
        assert_eq!(layout.state().pending, "2.0.2");
        assert!(!layout.versions().join("2.0.2.tmp").exists());
    }

    #[test]
    fn paczka_z_inna_wersja_albo_bez_programu_albo_ze_sciezka_na_zewnatrz_jest_odrzucana() {
        let d = tempfile::tempdir().unwrap();
        let layout = Layout { root: d.path().to_path_buf() };
        installed(d.path(), "2.0.1");
        InstallState { current: "2.0.1".into(), ..Default::default() }.save(d.path()).unwrap();
        let zip = d.path().join("p.zip");
        make_zip(&zip, &[("wersja.txt", b"2.0.3"), (Program::Genea.exe(), b"x"), (Program::Foto.exe(), b"x")]);
        assert!(stage(&layout, &manifest("2.0.2"), &zip).unwrap_err().contains("2.0.3"));
        make_zip(&zip, &[("wersja.txt", b"2.0.2"), (Program::Genea.exe(), b"x")]);
        assert!(stage(&layout, &manifest("2.0.2"), &zip).is_err());
        make_zip(&zip, &[("../ucieczka.txt", b"x")]);
        assert!(stage(&layout, &manifest("2.0.2"), &zip).is_err());
        assert!(!d.path().join("ucieczka.txt").exists());
        // nothing is left after failed attempts, the state is unchanged
        assert!(!layout.version_dir("2.0.2").exists() && !layout.versions().join("2.0.2.tmp").exists());
        assert_eq!(layout.state().pending, "");
        assert!(stage(&layout, &manifest("2.0.1"), &zip).is_err(), "ta sama wersja co bieżąca");
    }

    #[test]
    fn potwierdzenie_startu_sprzata_tylko_niepotrzebne_wersje() {
        let d = tempfile::tempdir().unwrap();
        let layout = Layout { root: d.path().to_path_buf() };
        for v in ["2.0.1", "2.0.2", "2.0.3", "2.0.4"] {
            installed(d.path(), v);
        }
        std::fs::create_dir_all(layout.versions().join("2.0.5.tmp")).unwrap();
        InstallState {
            current: "2.0.3".into(),
            previous: "2.0.2".into(),
            pending: "2.0.4".into(),
            confirmed: false,
            attempts: 1,
            rejected: vec![],
        }
        .save(d.path())
        .unwrap();
        confirm_startup(&layout, "2.0.3").unwrap();
        let s = layout.state();
        assert!(s.confirmed && s.attempts == 0);
        let mut left = layout.installed();
        left.sort();
        assert_eq!(left, vec!["2.0.2", "2.0.3", "2.0.4"]);
        assert!(!layout.versions().join("2.0.5.tmp").exists());
    }

    #[test]
    fn program_startowy_z_paczki_trafia_do_katalogu_instalacji() {
        let d = tempfile::tempdir().unwrap();
        let layout = Layout { root: d.path().to_path_buf() };
        installed(d.path(), "2.0.2");
        let name = if cfg!(windows) { "genea-launcher.exe" } else { "genea-launcher" };
        std::fs::write(layout.version_dir("2.0.2").join(name), b"NOWY").unwrap();
        std::fs::write(layout.launcher(Program::Genea), b"STARY").unwrap();
        assert_eq!(refresh_launchers(&layout, "2.0.2"), 2);
        assert_eq!(std::fs::read(layout.launcher(Program::Foto)).unwrap(), b"NOWY");
        assert_eq!(refresh_launchers(&layout, "2.0.2"), 0, "bez zmian, gdy już taki sam");
    }

    #[test]
    fn suma_pliku() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a");
        std::fs::write(&f, b"abc").unwrap();
        let m =
            Manifest { rozmiar: 3, sha256: "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD".into(), ..manifest("2.0.2") };
        assert!(file_matches(&f, &m));
        assert!(!file_matches(&f, &Manifest { rozmiar: 4, ..m.clone() }));
    }
}
