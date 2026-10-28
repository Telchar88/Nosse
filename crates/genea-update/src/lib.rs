// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Bezpieczne aktualizacje Genei i Genei Foto (port zasad z wersji C#).
//!
//! PRIORYTET: dane. Przebieg: (1) opis wydania `genea.json` + podpis `genea.json.sig` (ECDSA P-256, SHA-256, IEEE P1363),
//! sprawdzany kluczami publicznymi wbudowanymi w program ZANIM cokolwiek z opisu zostanie użyte; (2) paczka ZIP z kontrolą
//! rozmiaru i SHA-256 z podpisanego opisu; (3) kopię bazy robi aplikacja (nie ta biblioteka); (4) rozpakowanie do
//! `wersje/<x>.tmp`, kontrola zawartości, przeniesienie do `wersje/<x>`; bieżąca wersja NIETKNIĘTA; (5) `stan.txt: pending=x`,
//! przełączenie robi program startowy przy następnym uruchomieniu. Niepotwierdzony start → propozycja powrotu.
//!
//! Układ instalacji (`Layout`): `<katalog>/Genea.exe`, `<katalog>/GeneaFoto.exe` (program startowy, ten sam plik pod dwiema
//! nazwami), `<katalog>/stan.txt`, `<katalog>/wersje/<x.y.z>/` = pełny program (obie aplikacje + modele). Danych tu NIE MA.

pub mod install;
pub mod layout;
pub mod manifest;
#[cfg(feature = "net")]
pub mod service;
pub mod sig;
pub mod state;

pub use layout::{Layout, Program};
pub use manifest::Manifest;
pub use state::InstallState;

/// Adres opisu najnowszego wydania. Wydania leżą w publicznym repozytorium (tylko pliki wydań; kod zostaje lokalnie).
/// Nazwa `genea.json` jest INNA niż opis wersji 1 (`aktualizacja.json`), żeby stare programy nie widziały paczek wersji 2.
pub const DEFAULT_MANIFEST_URL: &str = "https://github.com/Telchar88/AplikacjaGenealogiczna/releases/latest/download/genea.json";

/// Nazwa produktu w opisie wydania (jedna paczka zawiera obie aplikacje — mają wspólny numer wersji).
pub const PRODUCT: &str = "Genea";

/// Porównanie wersji „a.b.c” liczbowo (brakujące człony = 0; śmieci = 0).
pub fn cmp_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| -> Vec<u64> { s.trim().split('.').map(|p| p.trim().parse::<u64>().unwrap_or(0)).collect() };
    let (x, y) = (parse(a), parse(b));
    for i in 0..x.len().max(y.len()) {
        let o = x.get(i).copied().unwrap_or(0).cmp(&y.get(i).copied().unwrap_or(0));
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    std::cmp::Ordering::Equal
}

/// Poprawny numer wersji: 2–4 człony liczbowe.
pub fn is_version(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    (2..=4).contains(&parts.len()) && parts.iter().all(|p| !p.is_empty() && p.len() <= 6 && p.chars().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering::*;

    #[test]
    fn wersje_porownywane_liczbowo() {
        assert_eq!(cmp_versions("2.0.10", "2.0.9"), Greater);
        assert_eq!(cmp_versions("2.0", "2.0.0"), Equal);
        assert_eq!(cmp_versions("1.0.69", "2.0.1"), Less);
        assert!(is_version("2.0.1") && !is_version("2.0.x") && !is_version("2") && !is_version("../2.0"));
    }
}
