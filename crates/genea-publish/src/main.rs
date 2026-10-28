// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The owner's release tool for Genea 2 (counterpart of the earlier C# publisher, same keys).
//! The whole release flow is HERE and not in a PowerShell script: a script doing the same (password, download, `gh`) was
//! flagged as dangerous by the antivirus and removed (2026-10-26).
//!
//!   sprawdz <klucz.pem>
//! Only checks whether the password opens the key (exit code 0 = yes, 3 = wrong password).
//!
//!   wydanie [klucz.pem]
//! Run in the project directory AFTER `cargo build --release -p genea-app -p genea-photo-app -p genea-launcher`.
//! Builds the `Genea_<version>.zip` package (both apps, the launcher, models, `wersja.txt`), signs the
//! `genea.json` manifest and adds the version 1 manifest (see `V1_DIR_ENV`). Result: `dystrybucja/wydanie_genea-v<version>/`.
//! It uploads NOTHING; at the end it prints the `gh release create` command for the owner to run.
//!
//!   instalator
//! Also after `cargo build --release …`. Prepares `dystrybucja/build/<version>/` (the same as goes into the package) and builds
//! `dystrybucja/Instalator_Genea_<version>.exe` with the Inno Setup compiler (`installer/Genea.iss`). It does NOT run the installer.
//! Do this BEFORE `wydanie`, so the installer also lands in the release directory.
//!
//!   podpisz <klucz.pem> <paczka.zip> <wersja> <zmiany.txt> <katalog_wyjścia> <adres_paczki>
//!       Sam podpis gotowej paczki.
//!
//! Every signature is checked right away with the keys EMBEDDED IN THE PROGRAM; a key outside that list is rejected.
//! Password: a console prompt or the PUBLIKATOR_HASLO variable (set only in this process' environment, never permanently).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use genea_update::manifest::{Manifest, FORMAT};
use genea_update::sig::{embedded_keys, signing, verify};
use genea_update::{is_version, PRODUCT};
use sha2::{Digest, Sha256};

const REPO: &str = "Telchar88/AplikacjaGenealogiczna";
/// The last version 1 release manifest (with its signature). A Genea 2 release becomes the "latest" one in the same repository, and the old
/// programs ask exactly for the latest one, so they must keep getting THEIR OWN unchanged manifest (otherwise they would show an error).
/// The directory with this manifest comes from the GENEA_V1_RELEASE_DIR variable (optional; without it the release has no v1 manifest).
const V1_DIR_ENV: &str = "GENEA_V1_RELEASE_DIR";
const MODELS: [&str; 2] = ["yunet_2023mar.onnx", "sface_2021dec.onnx"];

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let code = match a.first().map(String::as_str) {
        Some("sprawdz") if a.len() == 2 => check(&a[1]),
        Some("wydanie") if a.len() <= 2 => release(a.get(1).cloned()),
        Some("instalator") if a.len() == 1 => installer(),
        Some("podpisz") if a.len() == 7 => match load(&a[1]) {
            Ok(k) => report(sign_package(&k, Path::new(&a[2]), &a[3], &read_notes(Path::new(&a[4])), Path::new(&a[5]), &a[6])),
            Err(c) => c,
        },
        _ => usage(),
    };
    std::process::exit(code);
}

fn usage() -> i32 {
    eprintln!("Użycie:\n  genea-publish sprawdz <klucz.pem>\n  genea-publish instalator\n  genea-publish wydanie [klucz.pem]\n  genea-publish podpisz <klucz.pem> <paczka.zip> <wersja> <zmiany.txt> <katalog_wyjścia> <adres_paczki>");
    1
}

fn report(r: Result<(), (i32, String)>) -> i32 {
    match r {
        Ok(()) => 0,
        Err((c, m)) => {
            eprintln!("{m}");
            c
        }
    }
}

fn password() -> String {
    match std::env::var("PUBLIKATOR_HASLO") {
        Ok(p) if !p.is_empty() => p,
        _ => rpassword::prompt_password("Hasło do klucza: ").unwrap_or_default(),
    }
}

fn load(path: &str) -> Result<signing::SigningKey, i32> {
    let pem = std::fs::read_to_string(path).map_err(|e| {
        eprintln!("Brak pliku klucza {path}: {e}");
        2
    })?;
    signing::load_key(&pem, &password()).map_err(|e| {
        eprintln!("{e}");
        3
    })
}

fn check(key: &str) -> i32 {
    match load(key) {
        Ok(_) => {
            println!("Hasło poprawne.");
            0
        }
        Err(c) => c,
    }
}

fn read_notes(p: &Path) -> String {
    std::fs::read_to_string(p).map(|t| t.trim_start_matches('\u{feff}').trim().to_string()).unwrap_or_default()
}

fn default_key() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Klucze_aktualizacji").join("klucz_glowny.pem")
}

/// The version from `[workspace.package]` in Cargo.toml (the single source of truth).
fn workspace_version(root: &Path) -> Option<String> {
    let t = std::fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let sec = &t[t.find("[workspace.package]")?..];
    let line = sec.lines().find(|l| l.trim_start().starts_with("version"))?;
    Some(line.split('"').nth(1)?.to_string())
}

struct Prepared {
    root: PathBuf,
    ver: String,
    files: Vec<(String, PathBuf)>,
}

/// Shared release checks and the package file list: version consistent across Cargo.toml and both tauri.conf.json, programs built
/// AFTER the last version number change, models in place.
fn prepare() -> Result<Prepared, (i32, String)> {
    let e2 = |m: String| (2, m);
    let root = std::env::current_dir().map_err(|e| e2(e.to_string()))?;
    let ver = workspace_version(&root).ok_or_else(|| e2("Uruchom w katalogu projektu (brak wersji w Cargo.toml).".into()))?;
    for c in ["crates/genea-app/tauri.conf.json", "crates/genea-photo-app/tauri.conf.json"] {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join(c)).map_err(|e| e2(format!("{c}: {e}")))?)
            .map_err(|e| e2(format!("{c}: {e}")))?;
        if v["version"].as_str() != Some(ver.as_str()) {
            return Err(e2(format!("{c} ma wersję {}, a Cargo.toml {ver} — wyrównaj przed publikacją.", v["version"])));
        }
    }
    // the programs must be built AFTER the last version number change
    let stamp = std::fs::metadata(root.join("Cargo.toml")).and_then(|m| m.modified()).map_err(|e| e2(e.to_string()))?;
    let exe = |n: &str| root.join("target").join("release").join(format!("{n}{}", std::env::consts::EXE_SUFFIX));
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for n in ["genea-app", "genea-photo-app", "genea-launcher"] {
        let p = exe(n);
        let m = std::fs::metadata(&p).and_then(|m| m.modified()).map_err(|_| {
            e2(format!("Brak {} — najpierw: cargo build --release -p genea-app -p genea-photo-app -p genea-launcher", p.display()))
        })?;
        if m < stamp {
            return Err(e2(format!("{} jest starszy niż ostatnia zmiana Cargo.toml — przebuduj (cargo build --release …).", p.display())));
        }
        files.push((p.file_name().unwrap().to_string_lossy().to_string(), p));
    }
    for m in MODELS {
        let p = root.join("models").join(m);
        if !p.is_file() {
            return Err(e2(format!("Brak modelu {}", p.display())));
        }
        files.push((format!("models/{m}"), p));
    }
    Ok(Prepared { root, ver, files })
}

fn installer() -> i32 {
    report((|| -> Result<(), (i32, String)> {
        let e2 = |m: String| (2, m);
        let Prepared { root, ver, files } = prepare()?;
        let build = root.join("dystrybucja").join("build").join(&ver);
        if build.exists() {
            std::fs::remove_dir_all(&build).map_err(|e| e2(format!("{}: {e}", build.display())))?;
        }
        for (name, src) in &files {
            let dst = build.join(name);
            std::fs::create_dir_all(dst.parent().unwrap()).map_err(|e| e2(e.to_string()))?;
            std::fs::copy(src, &dst).map_err(|e| e2(format!("{}: {e}", src.display())))?;
        }
        std::fs::write(build.join("wersja.txt"), &ver).map_err(|e| e2(e.to_string()))?;
        let iscc = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("Programs").join("Inno Setup 6").join("ISCC.exe");
        if !iscc.is_file() {
            return Err(e2(format!("Brak kompilatora Inno Setup: {}", iscc.display())));
        }
        println!("Kompilacja instalatora (Inno Setup)…");
        let st = std::process::Command::new(&iscc)
            .arg("/Q")
            .arg(format!("/DAppVer={ver}"))
            .arg(root.join("installer").join("Genea.iss"))
            .status()
            .map_err(|e| e2(e.to_string()))?;
        if !st.success() {
            return Err(e2("Kompilacja instalatora nie powiodła się.".into()));
        }
        let out = root.join("dystrybucja").join(format!("Instalator_Genea_{ver}.exe"));
        println!(
            "Gotowe: {} ({:.1} MB). Uruchamia go właściciel — ja instalatora nie uruchamiam.",
            out.display(),
            std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0) as f64 / 1048576.0
        );
        Ok(())
    })())
}

fn release(key: Option<String>) -> i32 {
    report((|| -> Result<(), (i32, String)> {
        let e2 = |m: String| (2, m);
        let Prepared { root, ver, files } = prepare()?;
        let tag = format!("genea-v{ver}");
        let dist = root.join("dystrybucja");
        let notes_path = dist.join(format!("zmiany_{ver}.txt"));
        let notes = read_notes(&notes_path);
        if notes.is_empty() {
            return Err(e2(format!("Brak listy zmian: {}", notes_path.display())));
        }
        let key = load(&key.unwrap_or_else(|| default_key().to_string_lossy().to_string())).map_err(|c| (c, String::new()))?;

        let out = dist.join(format!("wydanie_{tag}"));
        if out.exists() {
            std::fs::remove_dir_all(&out).map_err(|e| e2(format!("{}: {e}", out.display())))?;
        }
        std::fs::create_dir_all(&out).map_err(|e| e2(e.to_string()))?;
        let zip_path = out.join(format!("Genea_{ver}.zip"));
        println!("Paczka {} …", zip_path.display());
        write_zip(&zip_path, &files, &ver).map_err(|e| e2(format!("Paczka: {e}")))?;
        let url = format!("https://github.com/{REPO}/releases/download/{tag}/Genea_{ver}.zip");
        sign_package(&key, &zip_path, &ver, &notes, &out, &url)?;
        match std::env::var(V1_DIR_ENV) {
            Ok(dir) if !dir.trim().is_empty() => {
                for f in ["aktualizacja.json", "aktualizacja.json.sig"] {
                    let src = Path::new(&dir).join(f);
                    if std::fs::copy(&src, out.join(f)).is_err() {
                        eprintln!("UWAGA: brak {} — stare programy (wersja 1) pokażą błąd sprawdzania aktualizacji.", src.display());
                    }
                }
            }
            _ => eprintln!("Uwaga: nie ustawiono {V1_DIR_ENV} — wydanie bez opisu wersji 1 (potrzebny tylko, gdy ten sam adres obsługuje też stare programy)."),
        }
        let installer = dist.join(format!("Instalator_Genea_{ver}.exe"));
        if installer.is_file() {
            let _ = std::fs::copy(&installer, out.join(installer.file_name().unwrap()));
        }
        println!("\nGotowe: {}", out.display());
        let mut names = Vec::new();
        for e in std::fs::read_dir(&out).map_err(|e| e2(e.to_string()))?.flatten() {
            println!("  {:<36} {:>14} B", e.file_name().to_string_lossy(), e.metadata().map(|m| m.len()).unwrap_or(0));
            names.push(format!("\"{}\"", e.path().display()));
        }
        println!("\nWgranie (treść PUBLICZNA — uruchamia właściciel):");
        println!(
            "  gh release create {tag} {} --repo {REPO} --title \"Genea {ver}\" --notes-file \"{}\" --latest",
            names.join(" "),
            notes_path.display()
        );
        Ok(())
    })())
}

fn write_zip(path: &Path, files: &[(String, PathBuf)], version: &str) -> std::io::Result<()> {
    let f = std::fs::File::create(path)?;
    let mut z = zip::ZipWriter::new(f);
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    z.start_file("wersja.txt", opt)?;
    z.write_all(version.as_bytes())?;
    for (name, p) in files {
        z.start_file(name.as_str(), opt)?;
        std::io::copy(&mut std::fs::File::open(p)?, &mut z)?;
    }
    z.finish()?;
    Ok(())
}

fn sign_package(key: &signing::SigningKey, zip: &Path, version: &str, notes: &str, out_dir: &Path, url: &str) -> Result<(), (i32, String)> {
    if !is_version(version) {
        return Err((2, format!("Nieprawidłowa wersja: {version}")));
    }
    if !url.starts_with("https://") {
        return Err((2, "Adres paczki musi zaczynać się od https://".into()));
    }
    let (size, sha) = hash_file(zip).map_err(|e| (2, format!("Paczka {}: {e}", zip.display())))?;
    let m = Manifest {
        format: FORMAT,
        program: PRODUCT.into(),
        wersja: version.into(),
        paczka: url.into(),
        rozmiar: size,
        sha256: sha.clone(),
        zmiany: notes.into(),
        data: chrono::Local::now().format("%Y-%m-%d").to_string(),
    };
    m.validate().map_err(|e| (2, e))?;
    let json = serde_json::to_vec_pretty(&m).map_err(|e| (2, e.to_string()))?;
    let sig = signing::sign(key, &json);
    let id = verify(&json, &sig, &embedded_keys())
        .ok_or((3, "Ten klucz NIE jest wbudowany w program — programy odrzuciłyby to wydanie. Nic nie zapisano.".to_string()))?;
    std::fs::create_dir_all(out_dir)
        .and_then(|_| std::fs::write(out_dir.join("genea.json"), &json))
        .and_then(|_| std::fs::write(out_dir.join("genea.json.sig"), &sig))
        .map_err(|e| (2, format!("Zapis do {}: {e}", out_dir.display())))?;
    println!("Podpisano: {PRODUCT} {version} kluczem „{id}” (SHA-256 {}…, {size} B)", &sha[..16]);
    Ok(())
}

fn hash_file(p: &Path) -> std::io::Result<(u64, String)> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let r = f.read(&mut buf)?;
        if r == 0 {
            break;
        }
        n += r as u64;
        h.update(&buf[..r]);
    }
    Ok((n, h.finalize().iter().map(|b| format!("{b:02X}")).collect()))
}
