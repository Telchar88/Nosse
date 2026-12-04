// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Checks the export → import round trip on a COPY of the database: cargo run -p nosse-import --example gedcom_export_check -- <copy.sqlite> <result.ged>
//! NOTE: opening the database runs migrations, so use a copy of the file.

fn main() {
    let mut a = std::env::args().skip(1);
    let (db_path, out) = (a.next().expect("ścieżka bazy (kopii)"), a.next().expect("plik wyjściowy .ged"));
    let db = nosse_db::Db::open(std::path::Path::new(&db_path)).unwrap();
    for tree in db.list_trees().unwrap() {
        let persons = db.list_persons(tree.id).unwrap().len();
        let rels = db.tree_relationships(tree.id).unwrap();
        let spouses = rels.iter().filter(|r| r.kind == "Spouse").count();
        let text = nosse_import::export_gedcom(&db, &tree).unwrap();
        let src = nosse_import::parse_gedcom(&text);
        let children: usize = src.families.iter().map(|f| f.children.len()).sum();
        let with_parent: std::collections::HashSet<_> = src.families.iter().flat_map(|f| f.children.iter()).collect();
        println!(
            "{}: osób w bazie {persons}, w pliku {} | małżeństw w bazie {spouses}, rodzin z małżonkami w pliku {} | dzieci w rodzinach {children} (różnych {}) | ostrzeżenia {} | {} KB",
            tree.name, src.persons.len(), src.families.iter().filter(|f| f.husband.is_some() && f.wife.is_some()).count(), with_parent.len(), src.warnings.len(), text.len() / 1024
        );
        if tree.name.starts_with("Rodzina Ko") {
            std::fs::write(&out, text.as_bytes()).unwrap();
        }
    }
}
