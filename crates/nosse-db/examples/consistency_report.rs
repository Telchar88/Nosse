// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! A data check report for all trees in the database: cargo run -p nosse-db --example consistency_report -- <file.sqlite>
//! NOTE: opening the database runs migrations, so use a COPY of the file, not the live database.

fn main() {
    let path = std::env::args().nth(1).expect("podaj ścieżkę do pliku .sqlite (najlepiej kopii)");
    let db = nosse_db::Db::open(std::path::Path::new(&path)).expect("nie można otworzyć bazy");
    let places = db.place_index(true).unwrap();
    println!("== Indeks miejscowości: {} miejscowości; najczęstsze:", places.len());
    for p in places.iter().take(8) {
        println!("   {} — osób {}, ur. {}, zgon. {}, śluby {}", p.name, p.people, p.births, p.deaths, p.marriages);
    }
    if let Some(id) = std::env::args().nth(3) {
        let rows = db
            .ancestor_coverage(uuid::Uuid::parse_str(&id).unwrap(), 6, std::path::Path::new(&std::env::args().nth(2).unwrap()), 2026)
            .unwrap();
        let known = rows.iter().filter(|r| r.person_id.is_some()).count();
        let doc = |l: &str| rows.iter().filter(|r| r.person_id.is_some() && r.birth == l).count();
        println!(
            "== Mapa pokrycia: wierszy {}, znanych {known}; urodzenia: akt {}, źródło {}, data {}, brak {}",
            rows.len(),
            doc("certificate"),
            doc("source"),
            doc("date"),
            doc("none")
        );
    }
    for tree in db.list_trees().unwrap() {
        let issues = db.consistency_check(tree.id).unwrap();
        let count = |s: &str| issues.iter().filter(|i| i.severity == s).count();
        println!("== {}: sprzeczności {}, podejrzane {}, informacje {}", tree.name, count("error"), count("warning"), count("info"));
        let mut by_code: std::collections::BTreeMap<&str, usize> = Default::default();
        for i in &issues {
            *by_code.entry(i.code).or_default() += 1;
        }
        for (code, n) in by_code {
            println!("   {code}: {n}");
        }
        for i in issues.iter().filter(|i| i.severity == "error").take(8) {
            println!("   [błąd] {} — {} {:?}", i.person_name, i.code, i.args);
        }
        if let Some(dir) = std::env::args().nth(2) {
            let fc = db.file_check(tree.id, std::path::Path::new(&dir)).unwrap();
            let mut by: std::collections::BTreeMap<&str, usize> = Default::default();
            for i in &fc {
                *by.entry(i.code).or_default() += 1;
            }
            println!("   kontrola plików: {by:?}");
            for i in fc.iter().filter(|i| i.severity == "error").take(5) {
                println!("   [plik] {} — {} {:?}", i.person_name, i.code, i.args);
            }
        }
        let dups = db.possible_duplicates(tree.id).unwrap();
        let dc = |c: &str| dups.iter().filter(|g| g.confidence == c).count();
        println!("   duplikaty: pewne {}, średnie {}, niskie {}", dc("high"), dc("medium"), dc("low"));
        for g in dups.iter().filter(|g| g.confidence == "high").take(10) {
            println!("   [duplikat] {} x{} ({})", g.people[0].name, g.people.len(), g.people[0].birth_date);
        }
    }
}
