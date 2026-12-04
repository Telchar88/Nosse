// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Checks a GEDCOM file without writing to the database: counts people, families and warnings.
//! Usage: cargo run -p nosse-import --example gedcom_check -- path/to/file.ged

fn main() {
    let path = std::env::args().nth(1).expect("podaj ścieżkę do pliku .ged");
    let bytes = std::fs::read(&path).expect("nie można odczytać pliku");
    let (text, enc) = nosse_import::decode_text(&bytes);
    let src = nosse_import::parse_gedcom(&text);
    let f = |p: &nosse_import::ImportedPerson, get: fn(&nosse_import::ImportedPerson) -> bool| get(p);
    println!("Kodowanie: {enc}");
    println!("Osoby: {}", src.persons.len());
    println!("Rodziny: {}", src.families.len());
    println!("  z małżeństwem (mąż i żona): {}", src.families.iter().filter(|x| x.husband.is_some() && x.wife.is_some()).count());
    println!("  dzieci w rodzinach: {}", src.families.iter().map(|x| x.children.len()).sum::<usize>());
    println!("Osoby z datą urodzenia: {}", src.persons.iter().filter(|p| f(p, |p| !p.birth_date.is_empty())).count());
    println!("Osoby z miejscem urodzenia: {}", src.persons.iter().filter(|p| f(p, |p| !p.birth_place.is_empty())).count());
    println!("Kobiety z nazwiskiem panieńskim: {}", src.persons.iter().filter(|p| f(p, |p| !p.maiden_name.is_empty())).count());
    println!(
        "Osoby z wierszem „Nazwisko po mężu” w uwagach: {}",
        src.persons.iter().filter(|p| f(p, |p| p.notes.iter().any(|n| n.starts_with("Nazwisko po mężu")))).count()
    );
    println!(
        "Miejsca zamieszkania (bez urodzenia): {}",
        src.persons.iter().map(|p| p.residences.iter().filter(|r| r.reason != "Birth").count()).sum::<usize>()
    );
    println!("Ostrzeżenia: {}", src.warnings.len());
    for w in src.warnings.iter().take(20) {
        println!("  - {w}");
    }
    let odd: Vec<_> = src.persons.iter().filter(|p| p.birth_date.chars().any(|c| c.is_ascii_uppercase())).take(10).collect();
    if !odd.is_empty() {
        println!("Daty urodzenia wyglądające na niesformatowane (pierwsze 10):");
        for p in odd {
            println!("  - {}: {}", p.display_name(), p.birth_date);
        }
    }
}
