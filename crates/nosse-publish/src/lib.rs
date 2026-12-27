// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The owner's release flow for Nosse, used by the command line (`nosse-publish`) and by the window (`nosse-publish-app`).
//! The whole flow is HERE and not in a PowerShell script: a script doing the same (password, download, `gh`) was flagged as
//! dangerous by the antivirus and removed (2026-10-26).
//!
//! Steps, in order: (1) build the programs (`cargo build --release`), (2) the installer (Inno Setup), (3) the signed release
//! (`Nosse_<version>.zip` + `nosse.json` + `nosse.json.sig` in `dystrybucja/wydanie_v<version>/`), (4) upload to GitHub with
//! `gh` — PUBLIC content, so the caller must show [`upload_plan`] and get a confirmation first, (5) a check of what the
//! server really serves ([`verify_published`]).
//!
//! Linux (the module [`linux`]) joins in on request: the `.deb` package is built in WSL after step 2, step 3 also makes the signed
//! APT repository, and steps 4 and 5 cover it too.
//!
//! The password of the signing key is never written anywhere: the caller passes it in, it lives only in memory.

pub mod linux;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use nosse_update::manifest::{Manifest, FORMAT};
use nosse_update::sig::{embedded_keys, signing, verify};
use nosse_update::{is_version, PRODUCT, REPO};
use serde::Serialize;
use sha2::{Digest, Sha256};

pub use signing::SigningKey;

/// The face models that go into the package (from `models/`).
pub const MODELS: [&str; 2] = ["yunet_2023mar.onnx", "sface_2021dec.onnx"];
/// The programs in the package (cargo package names = exe names).
pub const PROGRAMS: [&str; 3] = ["nosse-app", "nosse-photo-app", "nosse-launcher"];

/// A line of progress for the user (console or window).
pub type Log<'a> = &'a (dyn Fn(&str) + Sync);

/// An error: exit code (2 = a problem with files/environment, 3 = the key or its password) and a message for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: i32,
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type Res<T> = Result<T, Error>;

fn e2(m: impl Into<String>) -> Error {
    Error { code: 2, message: m.into() }
}

fn e3(m: impl Into<String>) -> Error {
    Error { code: 3, message: m.into() }
}

// ---------------------------------------------------------------------------------------------------------------- names

pub fn tag(ver: &str) -> String {
    format!("v{ver}")
}
pub fn package_name(ver: &str) -> String {
    format!("Nosse_{ver}.zip")
}
pub fn installer_name(ver: &str) -> String {
    format!("Instalator_Nosse_{ver}.exe")
}
pub fn dist_dir(root: &Path) -> PathBuf {
    root.join("dystrybucja")
}
pub fn release_dir(root: &Path, ver: &str) -> PathBuf {
    dist_dir(root).join(format!("wydanie_{}", tag(ver)))
}
pub fn notes_path(root: &Path, ver: &str) -> PathBuf {
    dist_dir(root).join(format!("zmiany_{ver}.txt"))
}
pub fn release_title(ver: &str) -> String {
    format!("{PRODUCT} {ver}")
}
/// Where releases are downloaded from (the address the programs ask).
pub fn download_url(ver: &str, file: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/{}/{file}", tag(ver))
}

/// The default signing key: `%USERPROFILE%\Klucze_aktualizacji\klucz_glowny.pem` (outside the project and outside the cloud).
pub fn default_key() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).unwrap_or_default();
    PathBuf::from(home).join("Klucze_aktualizacji").join("klucz_glowny.pem")
}

/// The release notes (UTF-8, a BOM tolerated); missing file = empty.
pub fn read_notes(p: &Path) -> String {
    std::fs::read_to_string(p).map(|t| t.trim_start_matches('\u{feff}').trim().to_string()).unwrap_or_default()
}

/// The version from `[workspace.package]` in Cargo.toml (the single source of truth).
pub fn workspace_version(root: &Path) -> Option<String> {
    let t = std::fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let sec = &t[t.find("[workspace.package]")?..];
    let line = sec.lines().find(|l| l.trim_start().starts_with("version"))?;
    Some(line.split('"').nth(1)?.to_string())
}

/// The project directory: the nearest directory (from `start` upwards) whose Cargo.toml has `[workspace]` with a nosse-app member.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|d| std::fs::read_to_string(d.join("Cargo.toml")).is_ok_and(|t| t.contains("[workspace]") && t.contains("nosse-app")))
        .map(Path::to_path_buf)
}

fn exe_path(root: &Path, name: &str) -> PathBuf {
    root.join("target").join("release").join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

fn mtime(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn size(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len())
}

// --------------------------------------------------------------------------------------------------------------- status

/// One line of the readiness list.
#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub label: String,
    pub ok: bool,
    pub detail: String,
}

/// What is ready for publishing the current version.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub root: String,
    pub version: String,
    pub tag: String,
    pub repo: String,
    pub notes_path: String,
    pub notes: String,
    pub release_dir: String,
    pub checks: Vec<Check>,
}

/// The state of the project (reads files only).
pub fn status(root: &Path) -> Res<Status> {
    let ver = workspace_version(root).ok_or_else(|| e2(format!("{}: brak wersji w Cargo.toml.", root.display())))?;
    let mut checks = Vec::new();
    let mut add = |label: &str, ok: bool, detail: String| checks.push(Check { label: label.into(), ok, detail });

    let conf = version_consistency(root, &ver);
    add("Ta sama wersja w Cargo.toml i obu tauri.conf.json", conf.is_ok(), conf.err().map(|e| e.message).unwrap_or_default());

    let stamp = mtime(&root.join("Cargo.toml"));
    let stale: Vec<String> = PROGRAMS
        .iter()
        .filter(|n| match (mtime(&exe_path(root, n)), stamp) {
            (Some(m), Some(s)) => m < s,
            _ => true,
        })
        .map(|n| n.to_string())
        .collect();
    add(
        "Programy zbudowane po ostatniej zmianie wersji",
        stale.is_empty(),
        if stale.is_empty() { String::new() } else { format!("do zbudowania: {}", stale.join(", ")) },
    );

    let missing: Vec<&str> = MODELS.iter().copied().filter(|m| !root.join("models").join(m).is_file()).collect();
    add("Modele twarzy w models/", missing.is_empty(), missing.join(", "));

    let notes_p = notes_path(root, &ver);
    let notes = read_notes(&notes_p);
    add("Lista zmian", !notes.is_empty(), if notes.is_empty() { format!("brak pliku {}", notes_p.display()) } else { String::new() });

    let inst = dist_dir(root).join(installer_name(&ver));
    let inst_ok = match (mtime(&inst), stamp) {
        (Some(m), Some(s)) => m >= s,
        _ => false,
    };
    add("Instalator tej wersji", inst_ok, size(&inst).map(|s| format!("{:.1} MB", s as f64 / 1048576.0)).unwrap_or_else(|| "brak".into()));

    let rel = release_dir(root, &ver);
    let rel_ok = rel.join("nosse.json").is_file() && rel.join("nosse.json.sig").is_file() && rel.join(package_name(&ver)).is_file();
    add("Podpisane wydanie (paczka + opis + podpis)", rel_ok, if rel_ok { String::new() } else { "jeszcze nie przygotowane".into() });

    let deb = linux::deb_ready(root, &ver);
    add("Linux: pakiet .deb tej wersji", deb, if deb { String::new() } else { "do zbudowania".into() });
    let repo = linux::check_repository(root, &ver);
    add("Linux: podpisane repozytorium", repo.is_ok(), if repo.is_ok() { String::new() } else { "jeszcze nie przygotowane".into() });

    Ok(Status {
        root: root.display().to_string(),
        tag: tag(&ver),
        repo: REPO.into(),
        notes_path: notes_p.display().to_string(),
        notes,
        release_dir: rel.display().to_string(),
        version: ver,
        checks,
    })
}

fn version_consistency(root: &Path, ver: &str) -> Res<()> {
    for c in ["crates/nosse-app/tauri.conf.json", "crates/nosse-photo-app/tauri.conf.json"] {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join(c)).map_err(|e| e2(format!("{c}: {e}")))?)
            .map_err(|e| e2(format!("{c}: {e}")))?;
        if v["version"].as_str() != Some(ver) {
            return Err(e2(format!("{c} ma wersję {}, a Cargo.toml {ver} — wyrównaj przed publikacją.", v["version"])));
        }
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------------------ processes

/// No console flashing up from the window.
fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Runs a program and passes every output line to `log`; error = it could not start or ended with a non-zero code.
pub fn run_logged(cmd: Command, log: Log) -> Res<()> {
    let what = cmd.get_program().to_string_lossy().into_owned();
    match run_with_input(cmd, None, log)? {
        0 => Ok(()),
        n => Err(e2(format!("{what} zakończył się błędem ({n})."))),
    }
}

/// As [`run_logged`], but gives the program one line on its standard input (a password) and returns the exit code.
fn run_with_input(mut cmd: Command, input: Option<&str>, log: Log) -> Res<i32> {
    let what = cmd.get_program().to_string_lossy().into_owned();
    no_window(&mut cmd);
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e2(format!("Nie można uruchomić {what}: {e}")))?;
    if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
        // a program that ended before reading reports its own error
        let _ = pipe.write_all(text.as_bytes()).and_then(|_| pipe.write_all(b"\n"));
    }
    let (out, err) = (child.stdout.take(), child.stderr.take());
    std::thread::scope(|s| {
        if let Some(o) = out {
            s.spawn(move || pump(o, log));
        }
        if let Some(e) = err {
            pump(e, log);
        }
    });
    let st = child.wait().map_err(|e| e2(format!("{what}: {e}")))?;
    Ok(st.code().unwrap_or(-1))
}

/// Removes the colour codes the Linux scripts write (`ESC [ … letter`).
fn without_colours(s: &str) -> String {
    let mut parts = s.split("\u{1b}[");
    let mut out = parts.next().unwrap_or_default().to_string();
    for p in parts {
        out.push_str(p.trim_start_matches(|c: char| c.is_ascii_digit() || c == ';').get(1..).unwrap_or_default());
    }
    out
}

fn pump(r: impl Read, log: Log) {
    for line in BufReader::new(r).split(b'\n').map_while(Result::ok) {
        let s = String::from_utf8_lossy(&line);
        let s = without_colours(s.trim_end_matches('\r'));
        if !s.trim().is_empty() {
            log(&s);
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------ key

/// Loads the encrypted key with the given password.
pub fn load_key(path: &Path, password: &str) -> Res<SigningKey> {
    let pem = std::fs::read_to_string(path).map_err(|e| e2(format!("Brak pliku klucza {}: {e}", path.display())))?;
    signing::load_key(&pem, password).map_err(e3)
}

/// Checks the password AND that the key is one of those built into the programs; returns the key's name.
pub fn check_key(path: &Path, password: &str) -> Res<String> {
    let key = load_key(path, password)?;
    let probe = b"nosse-publish: proba klucza";
    verify(probe, &signing::sign(&key, probe), &embedded_keys())
        .ok_or_else(|| e3("Hasło jest dobre, ale tego klucza NIE ma w programach — wydanie byłoby odrzucone."))
}

// ---------------------------------------------------------------------------------------------------------------- steps

/// The account's home directory: the compiler would otherwise leave it in the programs (paths of the libraries' sources).
fn home_dir() -> Option<String> {
    ["USERPROFILE", "HOME"].iter().find_map(|v| std::env::var(v).ok()).filter(|h| h.len() > 3)
}

/// The compiler flags of a release: those already set in the environment plus the home directory written as `~`.
/// The \x1f separator (CARGO_ENCODED_RUSTFLAGS) allows spaces in the path.
fn release_rustflags(home: Option<&str>, existing: &str) -> String {
    let mut f: Vec<String> = existing.split_whitespace().map(str::to_string).collect();
    f.extend(home.map(|h| format!("--remap-path-prefix={h}=~")));
    f.join("\x1f")
}

/// Does the file contain the given text (regardless of letter case)?
fn contains_text(data: &[u8], text: &str) -> bool {
    let t = text.as_bytes();
    !t.is_empty() && data.windows(t.len()).any(|w| w.eq_ignore_ascii_case(t))
}

/// Step 1: `cargo build --release` of the three programs, without the account's name in them.
pub fn build_programs(root: &Path, log: Log) -> Res<()> {
    log("Budowanie programów (cargo build --release)…");
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root).arg("build").arg("--release").env("CARGO_TERM_COLOR", "never");
    let home = home_dir();
    let flags = release_rustflags(home.as_deref(), &std::env::var("RUSTFLAGS").unwrap_or_default());
    cmd.env("CARGO_ENCODED_RUSTFLAGS", flags);
    for p in PROGRAMS {
        cmd.arg("-p").arg(p);
    }
    run_logged(cmd, log)?;
    if let Some(h) = &home {
        for p in PROGRAMS {
            let exe = exe_path(root, p);
            let data = std::fs::read(&exe).map_err(|e| e2(format!("{}: {e}", exe.display())))?;
            if contains_text(&data, h) {
                return Err(e2(format!("{} zawiera ścieżkę katalogu domowego ({h}).", exe.display())));
            }
        }
    }
    log("Programy zbudowane.");
    Ok(())
}

struct Prepared {
    ver: String,
    files: Vec<(String, PathBuf)>,
}

/// Shared release checks and the package file list.
fn prepare(root: &Path) -> Res<Prepared> {
    let ver = workspace_version(root).ok_or_else(|| e2("Brak wersji w Cargo.toml."))?;
    version_consistency(root, &ver)?;
    let stamp = mtime(&root.join("Cargo.toml")).ok_or_else(|| e2("Brak Cargo.toml."))?;
    let mut files = Vec::new();
    for n in PROGRAMS {
        let p = exe_path(root, n);
        let m = mtime(&p).ok_or_else(|| e2(format!("Brak {} — najpierw zbuduj programy.", p.display())))?;
        if m < stamp {
            return Err(e2(format!("{} jest starszy niż ostatnia zmiana Cargo.toml — zbuduj programy ponownie.", p.display())));
        }
        files.push((p.file_name().unwrap_or_default().to_string_lossy().to_string(), p));
    }
    for m in MODELS {
        let p = root.join("models").join(m);
        if !p.is_file() {
            return Err(e2(format!("Brak modelu {}", p.display())));
        }
        files.push((format!("models/{m}"), p));
    }
    Ok(Prepared { ver, files })
}

/// The Inno Setup compiler (installed for the account by winget, or system-wide).
pub fn find_iscc() -> Option<PathBuf> {
    let mut c = Vec::new();
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        c.push(PathBuf::from(l).join("Programs").join("Inno Setup 6").join("ISCC.exe"));
    }
    for v in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(p) = std::env::var_os(v) {
            c.push(PathBuf::from(p).join("Inno Setup 6").join("ISCC.exe"));
        }
    }
    c.into_iter().find(|p| p.is_file())
}

/// Step 2: `dystrybucja/build/<version>/` and `dystrybucja/Instalator_Nosse_<version>.exe`. Does NOT run the installer.
pub fn build_installer(root: &Path, log: Log) -> Res<PathBuf> {
    let Prepared { ver, files } = prepare(root)?;
    let build = dist_dir(root).join("build").join(&ver);
    if build.exists() {
        std::fs::remove_dir_all(&build).map_err(|e| e2(format!("{}: {e}", build.display())))?;
    }
    for (name, src) in &files {
        let dst = build.join(name);
        std::fs::create_dir_all(dst.parent().unwrap_or(&build)).map_err(|e| e2(e.to_string()))?;
        std::fs::copy(src, &dst).map_err(|e| e2(format!("{}: {e}", src.display())))?;
    }
    std::fs::write(build.join("wersja.txt"), &ver).map_err(|e| e2(e.to_string()))?;
    let iscc = find_iscc().ok_or_else(|| e2("Brak kompilatora Inno Setup 6 (ISCC.exe)."))?;
    log("Kompilacja instalatora (Inno Setup)…");
    let mut cmd = Command::new(iscc);
    cmd.arg("/Q").arg(format!("/DAppVer={ver}")).arg(root.join("installer").join("Nosse.iss"));
    run_logged(cmd, log)?;
    let out = dist_dir(root).join(installer_name(&ver));
    let mb = size(&out).ok_or_else(|| e2(format!("Kompilator nie utworzył {}", out.display())))? as f64 / 1048576.0;
    log(&format!("Gotowe: {} ({mb:.1} MB). Instalatora nie uruchamiam — robi to właściciel.", out.display()));
    Ok(out)
}

/// Step 3: the package, the signed manifest and (when present) a copy of the installer in `dystrybucja/wydanie_v<version>/`.
/// `with_linux` adds the `.deb`; its repository is then made by [`linux::sign_repository`].
pub fn make_release(root: &Path, key: &SigningKey, with_linux: bool, log: Log) -> Res<PathBuf> {
    let Prepared { ver, files } = prepare(root)?;
    if with_linux && !linux::deb_ready(root, &ver) {
        return Err(e2(format!("Brak aktualnego pakietu Linuksa {} — zbuduj go.", linux::deb_path(root, &ver).display())));
    }
    let notes_p = notes_path(root, &ver);
    let notes = read_notes(&notes_p);
    if notes.is_empty() {
        return Err(e2(format!("Brak listy zmian: {}", notes_p.display())));
    }
    let out = release_dir(root, &ver);
    if out.exists() {
        std::fs::remove_dir_all(&out).map_err(|e| e2(format!("{}: {e}", out.display())))?;
    }
    std::fs::create_dir_all(&out).map_err(|e| e2(e.to_string()))?;
    let zip_path = out.join(package_name(&ver));
    log(&format!("Paczka {} …", zip_path.display()));
    write_zip(&zip_path, &files, &ver).map_err(|e| e2(format!("Paczka: {e}")))?;
    sign_package(key, &zip_path, &ver, &notes, &out, &download_url(&ver, &package_name(&ver)), log)?;
    let inst = dist_dir(root).join(installer_name(&ver));
    if inst.is_file() {
        std::fs::copy(&inst, out.join(installer_name(&ver))).map_err(|e| e2(format!("{}: {e}", inst.display())))?;
    } else {
        log("Uwaga: brak instalatora tej wersji — wydanie będzie bez niego (zbuduj go przed wydaniem).");
    }
    if with_linux {
        let deb = linux::deb_path(root, &ver);
        std::fs::copy(&deb, out.join(linux::deb_name(&ver))).map_err(|e| e2(format!("{}: {e}", deb.display())))?;
    }
    for (n, s) in release_files(&out)? {
        log(&format!("  {n:<36} {s:>14} B"));
    }
    log(&format!("Gotowe: {}", out.display()));
    Ok(out)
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

/// Signs a ready package: writes `nosse.json` + `nosse.json.sig` to `out_dir`; the signature is checked at once with the
/// keys BUILT INTO the programs (a key outside that list = nothing written).
pub fn sign_package(key: &SigningKey, zip: &Path, version: &str, notes: &str, out_dir: &Path, url: &str, log: Log) -> Res<()> {
    if !is_version(version) {
        return Err(e2(format!("Nieprawidłowa wersja: {version}")));
    }
    if !url.starts_with("https://") {
        return Err(e2("Adres paczki musi zaczynać się od https://"));
    }
    let (size, sha) = hash_file(zip).map_err(|e| e2(format!("Paczka {}: {e}", zip.display())))?;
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
    m.validate().map_err(e2)?;
    let json = serde_json::to_vec_pretty(&m).map_err(|e| e2(e.to_string()))?;
    let sig = signing::sign(key, &json);
    let id = verify(&json, &sig, &embedded_keys())
        .ok_or_else(|| e3("Ten klucz NIE jest wbudowany w program — programy odrzuciłyby to wydanie. Nic nie zapisano."))?;
    std::fs::create_dir_all(out_dir)
        .and_then(|_| std::fs::write(out_dir.join("nosse.json"), &json))
        .and_then(|_| std::fs::write(out_dir.join("nosse.json.sig"), &sig))
        .map_err(|e| e2(format!("Zapis do {}: {e}", out_dir.display())))?;
    log(&format!("Podpisano: {PRODUCT} {version} kluczem „{id}” (SHA-256 {}…, {size} B)", &sha[..16]));
    Ok(())
}

pub fn hash_file(p: &Path) -> std::io::Result<(u64, String)> {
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

/// The files of a release directory (name, size), sorted by name.
pub fn release_files(dir: &Path) -> Res<Vec<(String, u64)>> {
    let mut v: Vec<(String, u64)> = std::fs::read_dir(dir)
        .map_err(|e| e2(format!("{}: {e}", dir.display())))?
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.metadata().map(|m| m.len()).unwrap_or(0)))
        .collect();
    v.sort();
    Ok(v)
}

// --------------------------------------------------------------------------------------------------------------- GitHub

/// The GitHub command line (`gh`): on PATH or in its default installation directory.
pub fn find_gh() -> Option<PathBuf> {
    let name = format!("gh{}", std::env::consts::EXE_SUFFIX);
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join(&name))
        .chain(std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("GitHub CLI").join(&name)))
        .find(|p| p.is_file())
}

fn gh() -> Res<Command> {
    let p = find_gh().ok_or_else(|| e2("Brak programu GitHub CLI (gh). Zainstaluj go i zaloguj się: gh auth login"))?;
    let mut c = Command::new(p);
    c.env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
    Ok(c)
}

/// `gh` with output captured (quiet checks); `Ok(None)` = it ran and failed.
fn gh_capture(args: &[&str]) -> Res<Option<String>> {
    let mut c = gh()?;
    c.args(args).stdin(Stdio::null());
    no_window(&mut c);
    let out = c.output().map_err(|e| e2(format!("gh: {e}")))?;
    Ok(out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// What the upload would do — shown to the owner BEFORE anything goes out.
#[derive(Debug, Clone, Serialize)]
pub struct UploadPlan {
    pub repo: String,
    pub tag: String,
    pub title: String,
    pub notes_path: String,
    pub files: Vec<(String, u64)>,
    /// The release already exists: files are REPLACED (`gh release upload --clobber`) instead of creating a new one.
    pub release_exists: bool,
    pub logged_in_as: String,
    /// The APT repository, published right after the release; `None` = a release for Windows only.
    pub linux: Option<linux::RepositoryPlan>,
}

pub fn upload_plan(root: &Path) -> Res<UploadPlan> {
    let ver = workspace_version(root).ok_or_else(|| e2("Brak wersji w Cargo.toml."))?;
    let dir = release_dir(root, &ver);
    if !dir.join("nosse.json.sig").is_file() {
        return Err(e2("Najpierw przygotuj i podpisz wydanie."));
    }
    let user = gh_capture(&["api", "user", "--jq", ".login"])?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| e2("GitHub CLI nie jest zalogowany. W terminalu: gh auth login --web"))?;
    if gh_capture(&["repo", "view", REPO, "--json", "name"])?.is_none() {
        return Err(e2(format!("Repozytorium {REPO} nie istnieje albo nie masz do niego dostępu.")));
    }
    let release_exists = gh_capture(&["release", "view", &tag(&ver), "--repo", REPO, "--json", "tagName"])?.is_some();
    // a new tag is put on what GitHub has, so the sources of this version must be there first
    if !release_exists {
        let there = gh_capture(&["api", &format!("repos/{REPO}/commits/main"), "--jq", ".sha"])?.unwrap_or_default();
        if there.trim() != linux::git(root, &["rev-parse", "HEAD"])? {
            return Err(e2("Na GitHubie nie ma jeszcze ostatnich zmian w źródłach — najpierw wyślij je (git push), inaczej wydanie wskazywałoby stary kod."));
        }
    }
    Ok(UploadPlan {
        repo: REPO.into(),
        tag: tag(&ver),
        title: release_title(&ver),
        notes_path: notes_path(root, &ver).display().to_string(),
        files: release_files(&dir)?,
        release_exists,
        logged_in_as: user,
        linux: linux::plan(root, &ver)?,
    })
}

/// Step 4: uploads the release (PUBLIC). Call only after the owner confirmed [`upload_plan`].
pub fn upload(root: &Path, log: Log) -> Res<()> {
    let plan = upload_plan(root)?;
    let ver = workspace_version(root).unwrap_or_default();
    let dir = release_dir(root, &ver);
    let mut c = gh()?;
    if plan.release_exists {
        log(&format!("Wydanie {} już jest — podmieniam pliki…", plan.tag));
        c.args(["release", "upload", &plan.tag, "--repo", REPO, "--clobber"]);
    } else {
        log(&format!("Tworzę wydanie {} w {REPO}…", plan.tag));
        c.args(["release", "create", &plan.tag, "--repo", REPO, "--title", &plan.title, "--notes-file", &plan.notes_path, "--latest"]);
    }
    for (n, _) in &plan.files {
        c.arg(dir.join(n));
    }
    run_logged(c, log)?;
    if plan.release_exists {
        let mut c = gh()?;
        c.args(["release", "edit", &plan.tag, "--repo", REPO, "--latest"]);
        run_logged(c, log)?;
    }
    if let Some(l) = &plan.linux {
        linux::upload(root, &ver, l, log)?;
    }
    log("Wgrane.");
    Ok(())
}

/// Step 5: what the server REALLY serves under the address the programs ask: the manifest (signature with the embedded keys,
/// the same version and SHA-256 as the local one) and every file of the release (size).
pub fn verify_published(root: &Path, log: Log) -> Res<()> {
    let ver = workspace_version(root).ok_or_else(|| e2("Brak wersji w Cargo.toml."))?;
    let dir = release_dir(root, &ver);
    let local: Manifest =
        serde_json::from_slice(&std::fs::read(dir.join("nosse.json")).map_err(|e| e2(format!("Lokalny opis wydania: {e}")))?)
            .map_err(|e| e2(e.to_string()))?;
    log(&format!("Opis wydania z {} …", nosse_update::DEFAULT_MANIFEST_URL));
    let remote = nosse_update::manifest::fetch(nosse_update::DEFAULT_MANIFEST_URL, &embedded_keys()).map_err(e2)?;
    log("  podpis prawidłowy (klucz wbudowany w programy)");
    if remote.wersja != local.wersja || remote.sha256 != local.sha256 {
        return Err(e2(format!(
            "Serwer podaje wersję {} (SHA-256 {}…), a lokalnie jest {} ({}…). Czy to wydanie jest oznaczone jako najnowsze (Latest)?",
            remote.wersja,
            &remote.sha256[..12.min(remote.sha256.len())],
            local.wersja,
            &local.sha256[..12.min(local.sha256.len())]
        )));
    }
    log(&format!("  wersja {} i SHA-256 zgodne z lokalnymi", remote.wersja));
    for (name, local_size) in release_files(&dir)? {
        let url = download_url(&ver, &name);
        let got = remote_size(&url)?;
        if got != local_size {
            return Err(e2(format!("{name}: na serwerze {got} B, lokalnie {local_size} B.")));
        }
        log(&format!("  {name}: {got} B — zgodne"));
    }
    if linux::included(root, &ver) {
        linux::verify_published(root, &ver, &linux::repository_url(), log)?;
    }
    log("Kontrola zakończona: wszystko zgodne.");
    Ok(())
}

fn remote_size(url: &str) -> Res<u64> {
    let resp = ureq::head(url).timeout(std::time::Duration::from_secs(60)).call().map_err(|e| e2(format!("{url}: {e}")))?;
    resp.header("Content-Length").and_then(|v| v.trim().parse().ok()).ok_or_else(|| e2(format!("{url}: serwer nie podał rozmiaru.")))
}

// ---------------------------------------------------------------------------------------------------------------- notes

/// Creates `zmiany_<version>.txt` with a template when it does not exist; returns its path.
pub fn ensure_notes(root: &Path) -> Res<PathBuf> {
    let ver = workspace_version(root).ok_or_else(|| e2("Brak wersji w Cargo.toml."))?;
    let p = notes_path(root, &ver);
    if !p.exists() {
        std::fs::create_dir_all(dist_dir(root)).map_err(|e| e2(e.to_string()))?;
        std::fs::write(&p, format!("{PRODUCT} {ver}\n\n- \n")).map_err(|e| e2(format!("{}: {e}", p.display())))?;
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn project(ver: &str) -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        std::fs::write(
            r.join("Cargo.toml"),
            format!("[workspace]\nmembers = [\"crates/nosse-app\"]\n\n[workspace.package]\nversion = \"{ver}\"\n"),
        )
        .unwrap();
        for c in ["nosse-app", "nosse-photo-app"] {
            std::fs::create_dir_all(r.join("crates").join(c)).unwrap();
            std::fs::write(r.join("crates").join(c).join("tauri.conf.json"), format!("{{\"version\":\"{ver}\"}}")).unwrap();
        }
        t
    }

    #[test]
    fn programy_bez_katalogu_domowego() {
        let home = r"C:\Users\Jan Nowak";
        assert_eq!(release_rustflags(Some(home), ""), r"--remap-path-prefix=C:\Users\Jan Nowak=~");
        assert_eq!(release_rustflags(Some(home), "-D warnings"), format!("-D\x1fwarnings\x1f--remap-path-prefix={home}=~"));
        assert_eq!(release_rustflags(None, ""), "");
        assert!(contains_text(br"abc c:\users\jan nowak\.cargo", home));
        assert!(!contains_text(br"abc ~\.cargo", home));
    }

    #[test]
    fn nazwy_wydania() {
        assert_eq!(tag("2.1.0"), "v2.1.0");
        assert_eq!(package_name("2.1.0"), "Nosse_2.1.0.zip");
        assert_eq!(installer_name("2.1.0"), "Instalator_Nosse_2.1.0.exe");
        assert_eq!(download_url("2.1.0", "Nosse_2.1.0.zip"), format!("https://github.com/{REPO}/releases/download/v2.1.0/Nosse_2.1.0.zip"));
        assert!(nosse_update::DEFAULT_MANIFEST_URL.starts_with(&format!("https://github.com/{REPO}/")));
    }

    #[test]
    fn stan_pustego_projektu() {
        let t = project("2.1.0");
        let s = status(t.path()).unwrap();
        assert_eq!((s.version.as_str(), s.tag.as_str()), ("2.1.0", "v2.1.0"));
        let ok: Vec<bool> = s.checks.iter().map(|c| c.ok).collect();
        assert_eq!(ok, [true, false, false, false, false, false, false, false], "{:?}", s.checks);
        assert_eq!(find_root(&t.path().join("crates").join("nosse-app")).unwrap(), t.path());
    }

    #[test]
    fn niezgodna_wersja_i_brak_programow() {
        let t = project("2.1.0");
        std::fs::write(t.path().join("crates/nosse-photo-app/tauri.conf.json"), "{\"version\":\"2.0.9\"}").unwrap();
        assert!(!status(t.path()).unwrap().checks[0].ok);
        let e = build_installer(t.path(), &|_| {}).unwrap_err();
        assert!(e.message.contains("2.0.9"), "{e}");
    }

    #[test]
    fn lista_zmian_z_szablonu() {
        let t = project("2.1.0");
        let p = ensure_notes(t.path()).unwrap();
        assert_eq!(read_notes(&p), "Nosse 2.1.0\n\n-");
        std::fs::write(&p, "\u{feff}Moje zmiany").unwrap();
        ensure_notes(t.path()).unwrap();
        assert_eq!(read_notes(&p), "Moje zmiany", "istniejąca lista nietknięta");
    }

    #[test]
    fn dziennik_bez_kodow_kolorow() {
        assert_eq!(without_colours("\u{1b}[1m==> Gotowe: ż\u{1b}[0m"), "==> Gotowe: ż");
        assert_eq!(without_colours("\u{1b}[38;5;1mxx\u{1b}["), "xx");
    }

    #[test]
    fn wyjscie_programu_trafia_do_dziennika() {
        let lines = Mutex::new(Vec::new());
        let log = |s: &str| lines.lock().unwrap().push(s.to_string());
        let mut c = if cfg!(windows) { Command::new("cmd") } else { Command::new("sh") };
        if cfg!(windows) {
            c.args(["/C", "echo pierwsza& echo druga 1>&2& exit 3"]);
        } else {
            c.args(["-c", "echo pierwsza; echo druga 1>&2; exit 3"]);
        }
        let e = run_logged(c, &log).unwrap_err();
        let got = lines.lock().unwrap().clone();
        assert!(got.iter().any(|l| l.trim() == "pierwsza") && got.iter().any(|l| l.trim() == "druga"), "{got:?}");
        assert_eq!(e.code, 2);
    }
}
