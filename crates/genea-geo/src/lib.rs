// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Geokodowanie (Nominatim) i kafelki mapy OpenStreetMap z pamięcią podręczną na dysku.
//!
//! Oba serwisy wymagają identyfikowalnego `User-Agent` i rozsądnego tempa zapytań
//! (zasady użycia OSM). Kafelki pobiera backend, nie przeglądarka okna: WebView nie wysyła
//! poprawnego nagłówka, co kończyło się blokadą „403 Access blocked" w wersji Windows.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// UWAGA: zasady OSM zalecają w UA kontakt do autora aplikacji. Uzupełnić przed wydaniem.
pub const USER_AGENT: &str = "Genea/0.1 (desktop genealogy app)";

const NOMINATIM_URL: &str = "https://nominatim.openstreetmap.org/search";
const TILE_URL: &str = "https://tile.openstreetmap.org";
const MAX_ZOOM: u32 = 19;

#[derive(Debug, thiserror::Error)]
pub enum GeoError {
    #[error("błąd sieci: {0}")]
    Net(String),
    #[error("błąd odpowiedzi serwera: {0}")]
    Parse(String),
    #[error("błąd pliku: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeoHit {
    pub lat: f64,
    pub lon: f64,
    pub display_name: String,
}

/// Składa zapytanie z niepustych części adresu: „Długa 12a, Kraków, małopolskie, Polska".
pub fn build_query(street: &str, house_number: &str, city: &str, region: &str, country: &str) -> String {
    let street_line = [street.trim(), house_number.trim()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
    [street_line.as_str(), city.trim(), region.trim(), country.trim()]
        .iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Deserialize)]
struct RawHit {
    lat: String,
    lon: String,
    #[serde(default)]
    display_name: String,
}

/// Parsuje odpowiedź Nominatim (`format=json`): tablica z `lat`/`lon` jako tekst.
pub fn parse_nominatim(json: &str) -> Result<Vec<GeoHit>, GeoError> {
    let raw: Vec<RawHit> = serde_json::from_str(json).map_err(|e| GeoError::Parse(e.to_string()))?;
    raw.into_iter()
        .map(|h| {
            Ok(GeoHit {
                lat: h.lat.parse().map_err(|_| GeoError::Parse(format!("zła szerokość: {}", h.lat)))?,
                lon: h.lon.parse().map_err(|_| GeoError::Parse(format!("zła długość: {}", h.lon)))?,
                display_name: h.display_name,
            })
        })
        .collect()
}

static LAST_GEOCODE: Mutex<Option<Instant>> = Mutex::new(None);
static TILE_NET: Mutex<()> = Mutex::new(());

/// Szuka współrzędnych (do 5 trafień). Pilnuje limitu 1 zapytania na sekundę.
pub fn geocode(query: &str) -> Result<Vec<GeoHit>, GeoError> {
    let query = query.trim();
    if query.is_empty() {
        return Err(GeoError::Invalid("Podaj miejscowość lub adres.".into()));
    }
    {
        let mut last = LAST_GEOCODE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = *last {
            let wait = Duration::from_millis(1100).saturating_sub(t.elapsed());
            std::thread::sleep(wait);
        }
        *last = Some(Instant::now());
    }
    let body = ureq::get(NOMINATIM_URL)
        .set("User-Agent", USER_AGENT)
        .query("q", query)
        .query("format", "json")
        .query("limit", "5")
        .query("accept-language", "pl")
        .timeout(Duration::from_secs(15))
        .call()
        .map_err(|e| GeoError::Net(e.to_string()))?
        .into_string()?;
    parse_nominatim(&body)
}

fn tile_path(cache_dir: &Path, z: u32, x: u32, y: u32) -> PathBuf {
    cache_dir.join(z.to_string()).join(x.to_string()).join(format!("{y}.png"))
}

const PNG_MAGIC: [u8; 4] = [0x89, b'P', b'N', b'G'];

/// Zwraca kafelek PNG: z dysku, a gdy go nie ma, pobiera z OSM i zapamiętuje.
pub fn tile_cached(cache_dir: &Path, z: u32, x: u32, y: u32) -> Result<Vec<u8>, GeoError> {
    if z > MAX_ZOOM || x >= (1u32 << z) || y >= (1u32 << z) {
        return Err(GeoError::Invalid(format!("Zły kafelek {z}/{x}/{y}.")));
    }
    let path = tile_path(cache_dir, z, x, y);
    if let Ok(bytes) = fs::read(&path) {
        return Ok(bytes);
    }
    let _net = TILE_NET.lock().unwrap_or_else(|e| e.into_inner()); // jedno pobieranie naraz
    if let Ok(bytes) = fs::read(&path) {
        return Ok(bytes); // ktoś inny zdążył pobrać
    }
    let resp = ureq::get(&format!("{TILE_URL}/{z}/{x}/{y}.png"))
        .set("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(15))
        .call()
        .map_err(|e| GeoError::Net(e.to_string()))?;
    let mut bytes = Vec::new();
    resp.into_reader().take(2_000_000).read_to_end(&mut bytes)?;
    if !bytes.starts_with(&PNG_MAGIC) {
        return Err(GeoError::Parse("serwer map nie zwrócił obrazu".into()));
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, &bytes)?;
    fs::rename(&tmp, &path)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zapytanie_pomija_puste_czesci() {
        assert_eq!(build_query("Długa", "12a", "Kraków", "", "Polska"), "Długa 12a, Kraków, Polska");
        assert_eq!(build_query("", "", "Wieliczka", "małopolskie", ""), "Wieliczka, małopolskie");
        assert_eq!(build_query(" ", "", " ", "", ""), "");
    }

    #[test]
    fn parsuje_odpowiedz_nominatim() {
        let json =
            r#"[{"place_id":1,"lat":"50.0619474","lon":"19.9368564","display_name":"Kraków, małopolskie, Polska","importance":0.8}]"#;
        let hits = parse_nominatim(json).unwrap();
        assert_eq!(hits.len(), 1);
        assert!((hits[0].lat - 50.0619474).abs() < 1e-9);
        assert_eq!(hits[0].display_name, "Kraków, małopolskie, Polska");
        assert!(parse_nominatim("[]").unwrap().is_empty());
        assert!(parse_nominatim("nie json").is_err());
        assert!(parse_nominatim(r#"[{"lat":"x","lon":"1"}]"#).is_err());
    }

    #[test]
    fn kafelek_z_cache_bez_sieci() {
        let dir = tempfile::tempdir().unwrap();
        let p = tile_path(dir.path(), 5, 17, 10);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b"\x89PNGdane").unwrap();
        assert_eq!(tile_cached(dir.path(), 5, 17, 10).unwrap(), b"\x89PNGdane");
    }

    #[test]
    fn kafelek_poza_zakresem() {
        let dir = tempfile::tempdir().unwrap();
        assert!(tile_cached(dir.path(), 2, 4, 0).is_err());
        assert!(tile_cached(dir.path(), 25, 0, 0).is_err());
    }
}
