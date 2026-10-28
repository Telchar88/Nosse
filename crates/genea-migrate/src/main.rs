// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Usage:
//!   genea-migrate --dump C:\migracja\zrzut --data-dir C:\Genea-dane [--no-copy]
//!
//! Reads the JSON dump (tools/migracja/zrzut_mssql.ps1), creates a NEW Genea data directory with a SQLite database and copies of
//! the tree folders, and verifies the result at the end. It does not connect to MSSQL and changes nothing in the sources.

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
