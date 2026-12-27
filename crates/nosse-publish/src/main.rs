// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The owner's release tool for Nosse — the command-line face of the `nosse_publish` library (the window is `nosse-publish-app`).
//! Run in the project directory.
//!
//!   sprawdz <klucz.pem>       only checks the password and that the key is built into the programs (0 = OK, 3 = no)
//!   programy                  cargo build --release of the three programs
//!   instalator                the installer (Inno Setup); does NOT run it
//!   linux                     the .deb package, built in WSL from the last commit
//!   wydanie [klucz.pem]       the package + signed manifest in dystrybucja/wydanie_v<version>/ (Windows only)
//!   wydanie-linux [klucz.pem] the same with the .deb and the signed APT repository (asks for two passwords)
//!   sprawdz-linux             only checks the password of the APT repository key
//!   wgraj                     uploads the release to GitHub (PUBLIC) — shows the plan and asks for "TAK" first
//!   sprawdz-wydanie           checks what the server really serves
//!   podpisz <klucz.pem> <paczka.zip> <wersja> <zmiany.txt> <katalog_wyjścia> <adres_paczki>
//!
//! Password: a console prompt or the PUBLIKATOR_HASLO variable (set only in this process' environment, never permanently).
//! The password of the APT key: a prompt or PUBLIKATOR_HASLO_APT.

use std::path::{Path, PathBuf};

use nosse_publish as p;

const USAGE: &str = "Użycie: nosse-publish sprawdz <klucz.pem> | programy | instalator | linux | wydanie [klucz.pem]
       nosse-publish wydanie-linux [klucz.pem] | sprawdz-linux | wgraj | sprawdz-wydanie
       nosse-publish podpisz <klucz.pem> <paczka.zip> <wersja> <zmiany.txt> <katalog_wyjścia> <adres_paczki>";

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&a) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}", e.message);
            e.code
        }
    };
    std::process::exit(code);
}

fn root() -> p::Res<PathBuf> {
    std::env::current_dir()
        .ok()
        .and_then(|d| p::find_root(&d))
        .ok_or_else(|| p::Error { code: 2, message: "Uruchom w katalogu projektu.".into() })
}

fn run(a: &[String]) -> p::Res<()> {
    let log = |s: &str| println!("{s}");
    match a.first().map(String::as_str) {
        Some("sprawdz") if a.len() == 2 => {
            let id = p::check_key(Path::new(&a[1]), &password(KEY))?;
            println!("Hasło poprawne, klucz „{id}” jest wbudowany w programy.");
        }
        Some("programy") if a.len() == 1 => p::build_programs(&root()?, &log)?,
        Some("instalator") if a.len() == 1 => {
            p::build_installer(&root()?, &log)?;
        }
        Some("linux") if a.len() == 1 => {
            p::linux::build_package(&root()?, &log)?;
        }
        Some("sprawdz-linux") if a.len() == 1 => {
            p::linux::check_password(&root()?, &password(APT_KEY))?;
            println!("Hasło do klucza repozytorium Linuksa poprawne.");
        }
        Some(step @ ("wydanie" | "wydanie-linux")) if a.len() <= 2 => {
            let root = root()?;
            let key = a.get(1).map(PathBuf::from).unwrap_or_else(p::default_key);
            let k = p::load_key(&key, &password(KEY))?;
            if step == "wydanie" {
                p::make_release(&root, &k, false, &log)?;
            } else {
                let apt = password(APT_KEY);
                p::linux::check_password(&root, &apt)?;
                p::make_release(&root, &k, true, &log)?;
                p::linux::sign_repository(&root, &apt, &log)?;
            }
        }
        Some("wgraj") if a.len() == 1 => upload(&root()?, &log)?,
        Some("sprawdz-wydanie") if a.len() == 1 => p::verify_published(&root()?, &log)?,
        Some("podpisz") if a.len() == 7 => {
            let k = p::load_key(Path::new(&a[1]), &password(KEY))?;
            p::sign_package(&k, Path::new(&a[2]), &a[3], &p::read_notes(Path::new(&a[4])), Path::new(&a[5]), &a[6], &log)?;
        }
        _ => return Err(p::Error { code: 1, message: USAGE.into() }),
    }
    Ok(())
}

fn upload(r: &Path, log: p::Log) -> p::Res<()> {
    let plan = p::upload_plan(r)?;
    println!("Repozytorium: {} (zalogowany: {})", plan.repo, plan.logged_in_as);
    let what = if plan.release_exists { " — JUŻ ISTNIEJE, pliki zostaną podmienione" } else { " — nowe, oznaczone jako najnowsze" };
    println!("Wydanie: {} „{}”{what}", plan.tag, plan.title);
    for (n, s) in &plan.files {
        println!("  {n:<36} {s:>14} B");
    }
    if let Some(l) = &plan.linux {
        println!("Repozytorium Linuksa: wydanie „{}”{}", l.tag, if l.release_exists { " — pliki zostaną podmienione" } else { " — nowe" });
        for (n, s) in &l.files {
            println!("  {n:<36} {s:>14} B");
        }
    } else {
        println!("Bez Linuksa.");
    }
    println!("Treść będzie PUBLICZNA. Wpisz TAK, aby wgrać:");
    let mut l = String::new();
    std::io::stdin().read_line(&mut l).ok();
    if l.trim() != "TAK" {
        println!("Nic nie wgrano.");
        return Ok(());
    }
    p::upload(r, log)?;
    p::verify_published(r, log)
}

/// (variable, prompt)
type Ask = (&'static str, &'static str);
const KEY: Ask = ("PUBLIKATOR_HASLO", "Hasło do klucza: ");
const APT_KEY: Ask = ("PUBLIKATOR_HASLO_APT", "Hasło do klucza repozytorium Linuksa: ");

fn password((var, prompt): Ask) -> String {
    match std::env::var(var) {
        Ok(p) if !p.is_empty() => p,
        _ => rpassword::prompt_password(prompt).unwrap_or_default(),
    }
}
