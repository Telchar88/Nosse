// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Nazwy folderów osób: `drzewo/Nazwisko/Nazwisko_Imię_Rok/{zdjecia,dokumenty,inne}`.

use std::io;
use std::path::{Path, PathBuf};

pub const SUBFOLDERS: [&str; 3] = ["zdjecia", "dokumenty", "inne"];

/// Zastrzeżone nazwy plików w Windows (bez względu na wielkość liter i rozszerzenie).
const WINDOWS_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4",
    "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Najdłuższa nazwa pojedynczego elementu ścieżki (znaki). Zapas względem limitu 255 w Windows i Linuksie.
const MAX_COMPONENT: usize = 100;

/// Zamienia nazwę na bezpieczną na Linuksie I w Windowsie: znaki niedozwolone -> `_`,
/// bez kropek i spacji na brzegach (Windows je ucina), bez zastrzeżonych nazw (`CON`, `NUL`…),
/// z limitem długości. Dzięki temu dane są przenośne między systemami.
pub fn sanitize(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let mut out: String = cleaned.trim().trim_matches('.').trim().chars().take(MAX_COMPONENT).collect();
    out = out.trim_end_matches(['.', ' ']).to_string();
    let stem = out.split('.').next().unwrap_or("").to_uppercase();
    if WINDOWS_RESERVED.contains(&stem.as_str()) {
        out.insert(0, '_');
    }
    out
}

/// Zapis ścieżki względnej w bazie: zawsze z ukośnikami `/` (niezależnie od systemu),
/// żeby ta sama baza i paczka `.genpak` działały na Linuksie i w Windowsie.
pub fn to_db_path(p: &Path) -> String {
    p.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Pierwszy rok (4 cyfry, 1000–2199) znaleziony w tekście daty, np. "ok. 1918" -> 1918.
pub fn extract_year(date: &str) -> Option<i32> {
    let b: Vec<char> = date.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i - start == 4 {
                let y: i32 = b[start..i].iter().collect::<String>().parse().ok()?;
                if (1000..=2199).contains(&y) {
                    return Some(y);
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Nazwa podfolderu nazwiska (puste nazwisko -> "Nieznane").
pub fn surname_folder(last_name: &str) -> String {
    let s = sanitize(last_name);
    if s.is_empty() {
        "Nieznane".to_string()
    } else {
        s
    }
}

/// `Nazwisko_Imię_Rok`; z kilku imion bierzemy tylko pierwsze.
/// Gdy nie ma roku, nazwa kończy się na imieniu.
pub fn person_folder(first_name: &str, last_name: &str, birth_year: Option<i32>) -> String {
    let first = first_name.split_whitespace().next().unwrap_or("");
    let mut parts = vec![surname_folder(last_name)];
    let first = sanitize(first);
    if !first.is_empty() {
        parts.push(first);
    }
    if let Some(y) = birth_year {
        parts.push(y.to_string());
    }
    parts.join("_")
}

/// Ścieżka względna folderu osoby wewnątrz drzewa: `Nazwisko/Nazwisko_Imię_Rok`.
pub fn person_relative_path(first_name: &str, last_name: &str, birth_year: Option<i32>) -> PathBuf {
    PathBuf::from(surname_folder(last_name)).join(person_folder(first_name, last_name, birth_year))
}

/// Tworzy na dysku folder osoby z podfolderami; zwraca ścieżkę względną
/// do katalogu danych (`drzewo/Nazwisko/Nazwisko_Imię_Rok`).
pub fn create_person_folders(
    data_dir: &Path,
    tree_name: &str,
    first_name: &str,
    last_name: &str,
    birth_year: Option<i32>,
) -> io::Result<PathBuf> {
    let rel = PathBuf::from(sanitize(tree_name)).join(person_relative_path(first_name, last_name, birth_year));
    for sub in SUBFOLDERS {
        std::fs::create_dir_all(data_dir.join(&rel).join(sub))?;
    }
    Ok(rel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pierwsze_imie_i_rok() {
        assert_eq!(person_folder("Józef Antoni", "Wróblewski", Some(1947)), "Wróblewski_Józef_1947");
    }

    #[test]
    fn bez_roku() {
        assert_eq!(person_folder("Jan", "Nowak", None), "Nowak_Jan");
    }

    #[test]
    fn nazwy_zastrzezone_i_brzegi() {
        assert_eq!(sanitize("CON"), "_CON");
        assert_eq!(sanitize("nul.txt"), "_nul.txt");
        assert_eq!(sanitize("Kowalski."), "Kowalski");
        assert_eq!(sanitize("a".repeat(300).as_str()).chars().count(), 100);
        assert_eq!(sanitize("Conrad"), "Conrad");
    }

    #[test]
    fn sciezka_do_bazy_zawsze_z_ukosnikami() {
        let p = PathBuf::from("Drzewo").join("Nowak").join("Nowak_Jan_1900");
        assert_eq!(to_db_path(&p), "Drzewo/Nowak/Nowak_Jan_1900");
    }

    #[test]
    fn niedozwolone_znaki() {
        assert_eq!(surname_folder("A/B:C"), "A_B_C");
        assert_eq!(surname_folder("  "), "Nieznane");
    }

    #[test]
    fn rok_z_daty() {
        assert_eq!(extract_year("ok. 1918"), Some(1918));
        assert_eq!(extract_year("22 lutego 1968"), Some(1968));
        assert_eq!(extract_year("między 1734 a 1793"), Some(1734));
        assert_eq!(extract_year("11.11.1966r."), Some(1966));
        assert_eq!(extract_year("12345"), None);
        assert_eq!(extract_year(""), None);
    }

    #[test]
    fn sciezka() {
        assert_eq!(person_relative_path("Józef", "Wróblewski", Some(1947)), PathBuf::from("Wróblewski/Wróblewski_Józef_1947"));
    }

    #[test]
    fn tworzy_foldery() {
        let dir = std::env::temp_dir().join(format!("genea_test_{}", uuid::Uuid::now_v7()));
        let rel = create_person_folders(&dir, "Drzewo", "Jan", "Nowak", Some(1900)).unwrap();
        assert_eq!(rel, PathBuf::from("Drzewo/Nowak/Nowak_Jan_1900"));
        assert!(dir.join(&rel).join("zdjecia").is_dir());
        assert!(dir.join(&rel).join("dokumenty").is_dir());
        assert!(dir.join(&rel).join("inne").is_dir());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
