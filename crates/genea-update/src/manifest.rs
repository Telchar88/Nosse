// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The release manifest (`genea.json`) and fetching it. The manifest is used ONLY after its signature is verified.

use serde::{Deserialize, Serialize};

use crate::sig::{self, PublicKey};
use crate::{is_version, PRODUCT};

pub const FORMAT: u32 = 2;
#[cfg(feature = "net")]
const MAX_MANIFEST: u64 = 256 * 1024;
#[cfg(feature = "net")]
const MAX_SIG: u64 = 4 * 1024;
/// An upper bound on the package size — protection against an "endless" download.
pub const MAX_PACKAGE: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub program: String,
    pub wersja: String,
    /// The full https address of the ZIP package.
    pub paczka: String,
    pub rozmiar: u64,
    /// The package's SHA-256, hexadecimal (case-insensitive).
    pub sha256: String,
    #[serde(default)]
    pub zmiany: String,
    #[serde(default)]
    pub data: String,
}

/// Allowed addresses: https, and http only on this computer (tests with a local server).
pub fn url_allowed(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("https://")
        || u.starts_with("http://127.0.0.1:")
        || u.starts_with("http://127.0.0.1/")
        || u.starts_with("http://localhost:")
        || u.starts_with("http://localhost/")
}

impl Manifest {
    /// Checks the signature and contents. Returns the manifest and the identifier of the key that signed it.
    pub fn parse_verified(json: &[u8], sig_text: &str, keys: &[PublicKey]) -> Result<(Manifest, String), String> {
        let key = sig::verify(json, sig_text, keys).ok_or("Podpis opisu wydania jest nieprawidłowy — aktualizacja odrzucona.")?;
        let m: Manifest = serde_json::from_slice(json).map_err(|e| format!("Opis wydania jest uszkodzony: {e}"))?;
        m.validate()?;
        Ok((m, key))
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("Nieznany format opisu wydania ({}). Zaktualizuj program ręcznie (instalatorem).", self.format));
        }
        if self.program != PRODUCT {
            return Err(format!("Opis wydania dotyczy innego programu ({}).", self.program));
        }
        if !is_version(&self.wersja) {
            return Err(format!("Nieprawidłowy numer wersji w opisie: {}", self.wersja));
        }
        if !url_allowed(&self.paczka) {
            return Err("Adres paczki musi zaczynać się od https://".into());
        }
        if self.rozmiar == 0 || self.rozmiar > MAX_PACKAGE {
            return Err("Nieprawidłowy rozmiar paczki w opisie.".into());
        }
        if self.sha256.len() != 64 || !self.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("Nieprawidłowa suma SHA-256 w opisie.".into());
        }
        Ok(())
    }
}

#[cfg(feature = "net")]
/// Fetches text/bytes with a size limit; the address (also after a redirect) must be allowed.
pub fn get_limited(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    if !url_allowed(url) {
        return Err(format!("Niedozwolony adres: {url}"));
    }
    let resp = ureq::get(url).timeout(std::time::Duration::from_secs(30)).call().map_err(|e| match e {
        ureq::Error::Status(404, _) => "Na serwerze nie ma jeszcze żadnego wydania.".to_string(),
        ureq::Error::Status(c, _) => format!("Serwer odpowiedział kodem {c}."),
        other => format!("Brak połączenia z serwerem aktualizacji: {other}"),
    })?;
    if !url_allowed(resp.get_url()) {
        return Err("Przekierowanie na niedozwolony adres — przerwano.".into());
    }
    let mut buf = Vec::new();
    use std::io::Read;
    resp.into_reader().take(limit + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    if buf.len() as u64 > limit {
        return Err("Odpowiedź serwera jest za duża — przerwano.".into());
    }
    Ok(buf)
}

#[cfg(feature = "net")]
/// Pobiera i sprawdza opis wydania (`<url>` i `<url>.sig`).
pub fn fetch(url: &str, keys: &[PublicKey]) -> Result<Manifest, String> {
    if keys.is_empty() {
        return Err("Program nie ma kluczy do sprawdzania aktualizacji.".into());
    }
    let json = get_limited(url, MAX_MANIFEST)?;
    let sig = get_limited(&format!("{url}.sig"), MAX_SIG)?;
    Manifest::parse_verified(&json, &String::from_utf8_lossy(&sig), keys).map(|(m, _)| m)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> Manifest {
        Manifest {
            format: FORMAT,
            program: PRODUCT.into(),
            wersja: "2.0.2".into(),
            paczka: "https://github.com/x/y/releases/download/genea-v2.0.2/Genea_2.0.2.zip".into(),
            rozmiar: 100,
            sha256: "A".repeat(64),
            zmiany: "- poprawki".into(),
            data: "2026-10-26".into(),
        }
    }

    #[test]
    fn kontrola_tresci_opisu() {
        assert!(sample().validate().is_ok());
        assert!(Manifest { paczka: "http://evil.example/p.zip".into(), ..sample() }.validate().is_err());
        assert!(Manifest { paczka: "http://127.0.0.1:8765/p.zip".into(), ..sample() }.validate().is_ok());
        assert!(Manifest { program: "AplikacjaGenealogiczna".into(), ..sample() }.validate().is_err());
        assert!(Manifest { wersja: "2.0.2/../x".into(), ..sample() }.validate().is_err());
        assert!(Manifest { sha256: "zz".into(), ..sample() }.validate().is_err());
        assert!(Manifest { format: 1, ..sample() }.validate().is_err());
    }

    #[test]
    fn opis_wersji_1_nie_jest_przyjmowany_jako_opis_genei() {
        let data = include_bytes!("../tests/fixtures/v1_aktualizacja.json");
        let sig = include_str!("../tests/fixtures/v1_aktualizacja.json.sig");
        // the signature is valid, but it is a different format and a different program
        assert!(Manifest::parse_verified(data, sig, &crate::sig::embedded_keys()).is_err());
    }
}
