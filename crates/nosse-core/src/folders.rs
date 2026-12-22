// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Person folder names: `tree/Surname/Surname_First_Year/{zdjecia,dokumenty,inne}`.

use std::io;
use std::path::{Path, PathBuf};

pub const SUBFOLDERS: [&str; 3] = ["zdjecia", "dokumenty", "inne"];

/// File names reserved in Windows (regardless of case and extension).
const WINDOWS_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4",
    "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// The longest name of a single path element (characters). A margin below the 255 limit in Windows and Linux.
const MAX_COMPONENT: usize = 100;

/// Turns a name into one safe on Linux AND Windows: forbidden characters -> `_`,
/// no dots or spaces at the edges (Windows trims them), no reserved names (`CON`, `NUL`…),
/// with a length limit. This keeps the data portable between systems.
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

/// A relative path is stored in the database always with `/` slashes (regardless of the system),
/// so that the same database and `.genpak` package work on Linux and Windows.
pub fn to_db_path(p: &Path) -> String {
    p.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The first year (4 digits, 1000–2199) found in a date text, e.g. "ok. 1918" -> 1918.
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

/// `Surname_First_Year`; of several given names only the first is used.
/// When there is no year, the name ends with the first name.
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

/// The relative path of a person's folder inside the tree: `Surname/Surname_First_Year`.
pub fn person_relative_path(first_name: &str, last_name: &str, birth_year: Option<i32>) -> PathBuf {
    PathBuf::from(surname_folder(last_name)).join(person_folder(first_name, last_name, birth_year))
}

/// Creates a person's folder with subfolders on disk; returns the path relative
/// to the data directory (`tree/Surname/Surname_First_Year`).
pub fn create_person_folders(
    data_dir: &Path,
    tree_name: &str,
    first_name: &str,
    last_name: &str,
    birth_year: Option<i32>,
) -> io::Result<PathBuf> {
    let rel = PathBuf::from(sanitize(tree_name)).join(person_relative_path(first_name, last_name, birth_year));
    create_subfolders(&data_dir.join(&rel))?;
    Ok(rel)
}

/// Creates the folder (if needed) with its standard subfolders.
pub fn create_subfolders(folder: &Path) -> io::Result<()> {
    SUBFOLDERS.iter().try_for_each(|sub| std::fs::create_dir_all(folder.join(sub)))
}

/// The highest number appended to a folder name. Below 1000, so that a number is never mistaken for a birth year.
pub const MAX_FOLDER_NUMBER: u32 = 999;

/// The folder of the n-th person with the same data: `base`, `base_2`, `base_3`…
pub fn numbered_folder(base: &str, n: u32) -> String {
    if n <= 1 {
        base.to_string()
    } else {
        format!("{base}_{n}")
    }
}

/// When `actual` is `base` or its numbered variant (regardless of letter case) — the same variant spelled as in `base`.
pub fn matching_variant(actual: &str, base: &str) -> Option<String> {
    let (low, low_base) = (actual.to_lowercase(), base.to_lowercase());
    let rest = low.strip_prefix(&low_base)?;
    if rest.is_empty() {
        return Some(base.to_string());
    }
    let n: u32 = rest.strip_prefix('_')?.parse().ok()?;
    ((2..=MAX_FOLDER_NUMBER).contains(&n) && rest == format!("_{n}")).then(|| numbered_folder(base, n))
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
    fn numer_folderu_to_nie_rok() {
        assert_eq!(numbered_folder("T/N/N_Jan", 1), "T/N/N_Jan");
        assert_eq!(matching_variant("t/n/n_jan_2", "T/N/N_Jan").as_deref(), Some("T/N/N_Jan_2"));
        assert_eq!(matching_variant("T/N/N_Jan", "T/N/N_Jan").as_deref(), Some("T/N/N_Jan"));
        for other in ["T/N/N_Jan_1900", "T/N/N_Jan_1", "T/N/N_Jan_02", "T/N/N_Janina", "T/N/N_J"] {
            assert_eq!(matching_variant(other, "T/N/N_Jan"), None, "{other}");
        }
    }

    #[test]
    fn tworzy_foldery() {
        let dir = std::env::temp_dir().join(format!("nosse_test_{}", uuid::Uuid::now_v7()));
        let rel = create_person_folders(&dir, "Drzewo", "Jan", "Nowak", Some(1900)).unwrap();
        assert_eq!(rel, PathBuf::from("Drzewo/Nowak/Nowak_Jan_1900"));
        assert!(dir.join(&rel).join("zdjecia").is_dir());
        assert!(dir.join(&rel).join("dokumenty").is_dir());
        assert!(dir.join(&rel).join("inne").is_dir());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
