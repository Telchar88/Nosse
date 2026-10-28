// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Rozbijanie zapisu miejsca „Miejscowość, województwo, kraj" na części.

const VOIVODESHIPS: [&str; 16] = [
    "dolnośląskie",
    "kujawsko-pomorskie",
    "lubelskie",
    "lubuskie",
    "łódzkie",
    "małopolskie",
    "mazowieckie",
    "opolskie",
    "podkarpackie",
    "podlaskie",
    "pomorskie",
    "śląskie",
    "świętokrzyskie",
    "warmińsko-mazurskie",
    "wielkopolskie",
    "zachodniopomorskie",
];

/// Zwraca nazwę województwa (małymi literami), jeśli tekst nim jest („Małopolskie", „woj. małopolskie",
/// „Województwo Małopolskie"); inaczej `None`.
fn voivodeship(part: &str) -> Option<String> {
    let low = part.trim().to_lowercase();
    let low = low.trim_start_matches("województwo").trim_start_matches("woj.").trim().to_string();
    VOIVODESHIPS.contains(&low.as_str()).then_some(low)
}

/// (miejscowość, województwo/region, kraj).
/// - rozpoznane polskie województwo wyznacza podział: wcześniej miejscowość, później kraj;
/// - bez województwa: 1 część = miejscowość, 2 = miejscowość + kraj,
///   3 i więcej = miejscowość (z ewentualnymi środkowymi częściami), region, kraj.
pub fn split_place(s: &str) -> (String, String, String) {
    let parts: Vec<&str> = s.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Default::default();
    }
    if let Some(i) = parts.iter().position(|p| voivodeship(p).is_some()) {
        return (parts[..i].join(", "), voivodeship(parts[i]).unwrap(), parts[i + 1..].join(", "));
    }
    match parts.len() {
        1 => (parts[0].to_string(), String::new(), String::new()),
        2 => (parts[0].to_string(), String::new(), parts[1].to_string()),
        n => (parts[..n - 2].join(", "), parts[n - 2].to_string(), parts[n - 1].to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rozbija_miejsca() {
        assert_eq!(split_place("Kraków, małopolskie, Polska"), ("Kraków".into(), "małopolskie".into(), "Polska".into()));
        assert_eq!(split_place("Wieliczka, Województwo Małopolskie, Polska").1, "małopolskie");
        assert_eq!(split_place("Lwów, Ukraina"), ("Lwów".into(), "".into(), "Ukraina".into()));
        assert_eq!(split_place("Wieś"), ("Wieś".into(), "".into(), "".into()));
        assert_eq!(split_place("Wieś, Gmina, Powiat, Polska"), ("Wieś, Gmina".into(), "Powiat".into(), "Polska".into()));
        assert_eq!(split_place(" , "), Default::default());
        assert_eq!(split_place("Gdańsk, Polska, Europa").2, "Europa"); // bez województwa: ostatnia część to „kraj"
    }
}
