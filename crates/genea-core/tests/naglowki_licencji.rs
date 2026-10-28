// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Każdy plik źródłowy projektu (Rust, JS, CSS, PowerShell) ma na początku nagłówek licencji SPDX.
//! Pomijamy zależności dołączone w całości (`ui/vendor`), pliki generowane (`gen/`) i katalogi budowania.

use std::path::{Path, PathBuf};

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if !matches!(name.as_str(), "target" | ".git" | "vendor" | "gen" | "node_modules") {
                collect(&path, out);
            }
        } else if matches!(path.extension().and_then(|e| e.to_str()), Some("rs" | "js" | "css" | "ps1")) {
            out.push(path);
        }
    }
}

#[test]
fn kazdy_plik_zrodlowy_ma_naglowek_spdx() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let mut files = Vec::new();
    for sub in ["crates", "tools", "installer"] {
        let dir = root.join(sub);
        if dir.is_dir() {
            collect(&dir, &mut files);
        }
    }
    assert!(files.len() > 100, "za mało plików do sprawdzenia ({})", files.len());
    let missing: Vec<String> = files
        .iter()
        .filter(|f| !std::fs::read_to_string(f).unwrap().lines().take(3).any(|l| l.contains("SPDX-License-Identifier: GPL-3.0-or-later")))
        .map(|f| f.strip_prefix(&root).unwrap_or(f).display().to_string())
        .collect();
    assert!(missing.is_empty(), "brak nagłówka SPDX w plikach: {missing:#?}");
}
