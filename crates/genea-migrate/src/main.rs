// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Użycie:
//!   genea-migrate --dump C:\migracja\zrzut --data-dir C:\Genea-dane [--no-copy]
//!
//! Czyta zrzut JSON (tools/migracja/zrzut_mssql.ps1), tworzy NOWY katalog danych Genei z bazą SQLite i kopiami
//! folderów drzew, na końcu weryfikuje wynik. Nie łączy się z MSSQL i niczego nie zmienia w źródłach.

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let (Some(dump), Some(data)) = (get("--dump"), get("--data-dir")) else {
        eprintln!("Użycie: genea-migrate --dump <katalog zrzutu> --data-dir <NOWY pusty katalog> [--no-copy]");
        std::process::exit(2);
    };
    let opts = genea_migrate::Options { copy_files: !args.iter().any(|a| a == "--no-copy") };
    match genea_migrate::migrate(&dump, &data, &opts) {
        Ok(rep) if rep.problems.is_empty() => println!("\nMIGRACJA ZAKOŃCZONA, wszystkie kontrole OK."),
        Ok(rep) => {
            println!("\nMIGRACJA ZAKOŃCZONA Z PROBLEMAMI ({}):", rep.problems.len());
            for p in rep.problems {
                println!("  - {p}");
            }
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("BŁĄD: {e}");
            std::process::exit(2);
        }
    }
}
