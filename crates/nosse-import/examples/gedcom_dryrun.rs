// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! A trial GEDCOM import into an in-memory database (writes nothing to disk except folders in a temporary directory).
//! Usage: cargo run -p nosse-import --example gedcom_dryrun -- path/to/file.ged

fn main() {
    let path = std::env::args().nth(1).expect("podaj ścieżkę do pliku .ged");
    let (text, _) = nosse_import::decode_text(&std::fs::read(&path).expect("nie można odczytać pliku"));
    let src = nosse_import::parse_gedcom(&text);
    let tmp = std::env::temp_dir().join(format!("nosse_dryrun_{}", std::process::id()));
    let db = nosse_db::Db::open_in_memory().unwrap();
    let tree = db.create_tree("Próba").unwrap();
    let all: Vec<usize> = (0..src.persons.len()).collect();
    let t = std::time::Instant::now();
    let r = db
        .with_transaction(|db| nosse_import::commit(db, &tmp, &tree, &src, &all).map_err(|e| nosse_db::DbError::Invalid(e.to_string())))
        .unwrap();
    println!("Zapis: {:?}", t.elapsed());
    println!("Dodano osób: {}, pominięto: {}", r.added, r.skipped_existing);
    println!("Małżeństwa: {}, rodzic–dziecko: {}", r.spouse_links, r.child_links);
    println!("Ostrzeżenia: {}", r.warnings.len());
    for w in r.warnings.iter().take(15) {
        println!("  - {w}");
    }
    let persons = db.list_persons(tree.id).unwrap();
    println!("W bazie: {} osób", persons.len());
    let mut with_parents = 0;
    for p in &persons {
        if db.family_of(p.id).unwrap().iter().any(|m| m.role == "parent") {
            with_parents += 1;
        }
    }
    println!("Osób z co najmniej jednym rodzicem: {with_parents}");
    let _ = std::fs::remove_dir_all(&tmp);
}
