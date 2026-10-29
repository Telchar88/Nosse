// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! User-visible text of the UI belongs in the language dictionaries (`ui/i18n/<code>.js`), never in the scripts or in `index.html`.
//! This test finds text that slipped back into the scripts: a Polish letter or a common Polish interface word outside a comment.
//!
//! Data that must stay in Polish (stored values, recognition tables) carries the marker `i18n-ignore` on its line.
//! `dateentry.js` and `reader.js` are exempt as whole files: month names for recognizing dates, and the prompt for the AI chat,
//! whose answer format (Polish JSON keys) is a data contract.

use std::path::{Path, PathBuf};

const EXEMPT_FILES: [&str; 2] = ["dateentry.js", "reader.js"];
const MARKER: &str = "i18n-ignore";
const WORDS: [&str; 24] = [
    "Anuluj", "Zapisz", "Usuń", "Dodaj", "Edytuj", "Wybierz", "Nazwa", "Plik", "Podaj", "Zamknij", "Szukaj", "Osoba", "Drzewo", "Utwórz",
    "Wczytaj", "Pokaż", "Otwórz", "Imię", "Nazwisko", "Data", "Miejsce", "Opis", "Rodzaj", "Brak",
];

fn is_polish_letter(c: char) -> bool {
    "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ".contains(c)
}

/// The code of a line without its comments (`// …` outside of strings is rare in these scripts, so a simple cut is enough).
fn code_part(line: &str) -> String {
    let t = line.trim_start();
    if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") || t.starts_with("<!--") {
        return String::new();
    }
    match line.find(" // ") {
        Some(i) => line[..i].to_string(),
        None => line.to_string(),
    }
}

fn has_word(code: &str, word: &str) -> bool {
    code.match_indices(word).any(|(i, _)| {
        let before = code[..i].chars().next_back();
        let after = code[i + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if !matches!(name.as_str(), "vendor" | "i18n" | "target" | "gen" | "node_modules") {
                collect(&path, out);
            }
        } else if matches!(path.extension().and_then(|e| e.to_str()), Some("js" | "html")) && !EXEMPT_FILES.contains(&name.as_str()) {
            out.push(path);
        }
    }
}

#[test]
fn napisy_interfejsu_sa_w_slownikach() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("crates");
    let mut files = Vec::new();
    for app in ["genea-app", "genea-photo-app"] {
        collect(&root.join(app).join("ui"), &mut files);
    }
    assert!(files.len() > 20, "too few files to check ({})", files.len());
    let mut found = Vec::new();
    for f in &files {
        let is_html = f.extension().is_some_and(|e| e == "html");
        for (n, line) in std::fs::read_to_string(f).unwrap().lines().enumerate() {
            if line.contains(MARKER) {
                continue;
            }
            let code = if is_html { line.to_string() } else { code_part(line) };
            // in HTML the text of elements with data-i18n is only a fallback, written in English
            if code.chars().any(is_polish_letter) || WORDS.iter().any(|w| has_word(&code, w)) {
                found.push(format!(
                    "{}:{}: {}",
                    f.strip_prefix(&root).unwrap_or(f).display(),
                    n + 1,
                    code.trim().chars().take(100).collect::<String>()
                ));
            }
        }
    }
    assert!(found.is_empty(), "text outside the dictionaries (move it to ui/i18n, or mark data with `{MARKER}`):\n{}", found.join("\n"));
}
