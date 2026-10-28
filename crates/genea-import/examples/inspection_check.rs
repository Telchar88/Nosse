// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Checks the inspection on a COPY of the database: inspection_check <copy.sqlite> <tree_name_fragment> <result.xlsx>
//! Creates the sheet, reads it back unchanged (nothing should change) and prints the counts.
use std::path::Path;

use genea_db::Db;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let db = Db::open(Path::new(&a[1])).unwrap();
    let tree = db.list_trees().unwrap().into_iter().find(|t| t.name.contains(a[2].as_str())).expect("brak drzewa");
    let s = genea_import::inspection_create(&db, tree.id, Path::new(&a[3])).unwrap();
    println!("arkusz: osób {}, braków {}", s.persons, s.missing);
    let r = genea_import::inspection_apply(&db, tree.id, Path::new(&a[3])).unwrap();
    println!(
        "wczytanie bez zmian: wierszy {}, osób zmienionych {}, ślubów {}, adresów {}+{}, pominięte ślub {}, obce {}",
        r.rows_read, r.persons_changed, r.marriages_changed, r.residences_changed, r.residences_created, r.marriage_skipped, r.unknown_rows
    );
    for c in r.changes.iter().take(5) {
        println!("  {c}");
    }
}
