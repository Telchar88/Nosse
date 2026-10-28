// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Sprawdzenie skanu nowych plików na KOPII bazy (bez zapisu): scan_check <kopia.sqlite> <katalog_danych> <fragment_nazwy_drzewa>
use genea_db::Db;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let db = Db::open(Path::new(&a[1])).unwrap();
    for t in db.list_trees().unwrap().into_iter().filter(|t| t.name.contains(a[3].as_str())) {
        let t0 = std::time::Instant::now();
        let found = db.find_unregistered(t.id, Path::new(&a[2])).unwrap();
        println!("drzewo {:?}: nowych plików {} ({:?})", t.name, found.len(), t0.elapsed());
        for f in found.iter().take(5) {
            println!("  {} / {} [{}]", f.person, f.rel_path, f.kind);
        }
    }
}
