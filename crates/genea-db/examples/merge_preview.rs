// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Podgląd scalania dla wszystkich grup duplikatów drzew: cargo run -p genea-db --example merge_preview -- <KOPIA.sqlite>
//! Każde scalenie jest wykonywane na próbę i WYCOFYWANE (dry-run). Używaj KOPII pliku (otwarcie bazy uruchamia migracje).

fn main() {
    let path = std::env::args().nth(1).expect("podaj ścieżkę do KOPII bazy");
    let db = genea_db::Db::open(std::path::Path::new(&path)).unwrap();
    for tree in db.list_trees().unwrap() {
        for g in db.possible_duplicates(tree.id).unwrap() {
            let keep = &g.people[0];
            for p in &g.people[1..] {
                let r = db.merge_persons(keep.id, p.id, true).unwrap();
                println!("{:>6} {} ({} | {}) <- {}: wypełni {:?}, relacje {}+{} scal., drzewa +{}/-{}, przeniesie {:?}, pliki-duplikaty {}, ostrz. {:?}",
                    g.confidence, keep.name, keep.birth_date, tree.name, p.birth_place, r.filled_fields, r.relationships_moved, r.relationships_merged, r.trees_moved, r.trees_dropped, r.moved, r.media_duplicates_dropped, r.warnings);
            }
        }
    }
    // sprawdzenie, że podgląd niczego nie zmienił
    let n: usize = db.list_trees().unwrap().iter().map(|t| db.list_persons(t.id).unwrap().len()).sum();
    println!("osób po podglądach: {n} (powinno być bez zmian: 1268)");
}
