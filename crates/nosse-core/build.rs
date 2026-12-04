// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Embeds the translation files from `locales/<app>/<code>.json` into the program.
//! Adding a language = dropping a new JSON file there; no code has to change.

use std::fmt::Write as _;
use std::path::PathBuf;

const APPS: [&str; 2] = ["nosse-app", "nosse-photo-app"];

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("..").join("..").join("locales");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut out = String::new();
    for app in APPS {
        let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(root.join(app))
            .unwrap_or_else(|e| panic!("cannot read locales/{app}: {e}"))
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .map(|p| (p.file_stem().unwrap().to_string_lossy().to_string(), p.canonicalize().unwrap()))
            .collect();
        files.sort();
        let name = app.to_uppercase().replace('-', "_");
        writeln!(out, "/// Translation files of `{app}`: (language code, JSON text).\npub const {name}: &[(&str, &str)] = &[").unwrap();
        for (code, path) in files {
            // `\\?\` prefix of canonical Windows paths is accepted by include_str!
            writeln!(out, "    ({code:?}, include_str!({:?})),", path.to_string_lossy()).unwrap();
        }
        writeln!(out, "];").unwrap();
    }
    std::fs::write(PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("locales.rs"), out).unwrap();
}
