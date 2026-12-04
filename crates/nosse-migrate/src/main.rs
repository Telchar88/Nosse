// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Usage:
//!   nosse-migrate --dump C:\migracja\zrzut --data-dir C:\Nosse-dane [--no-copy] [--with-work-folders]
//!
//! Reads the JSON dump (tools/migracja/zrzut_mssql.ps1), creates a NEW Nosse data directory with a SQLite database and copies of
//! the tree folders, and verifies the result at the end. Folders whose name starts with `_` (work folders) are left
//! out unless `--with-work-folders` is given; files in them that the data refers to are copied anyway. It does not connect to MSSQL and changes nothing in the sources.

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let (Some(dump), Some(data)) = (get("--dump"), get("--data-dir")) else {
        eprintln!("Użycie: nosse-migrate --dump <katalog zrzutu> --data-dir <NOWY pusty katalog> [--no-copy] [--with-work-folders]");
        std::process::exit(2);
    };
    let opts = nosse_migrate::Options {
        copy_files: !args.iter().any(|a| a == "--no-copy"),
        skip_underscore_dirs: !args.iter().any(|a| a == "--with-work-folders"),
    };
    match nosse_migrate::migrate(&dump, &data, &opts) {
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
