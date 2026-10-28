// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Sprawdzenie kopii drzewa na KOPII bazy: tree_zip_check <kopia.sqlite> <katalog_plików_oryginalnych> <nazwa_drzewa> <wynik.zip> <pusty_katalog_docelowy>
//! Pliki oryginalne są tylko czytane; zapis idzie wyłącznie do wskazanego pliku ZIP i pustego katalogu docelowego.
use std::path::Path;

use genea_db::Db;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let db = Db::open(Path::new(&a[1])).unwrap();
    let data = Path::new(&a[2]);
    let tree = db.list_trees().unwrap().into_iter().find(|t| t.name.contains(a[3].as_str())).expect("brak drzewa");
    let t0 = std::time::Instant::now();
    let r = genea_sync::export_tree(&db, data, tree.id, Path::new(&a[4])).unwrap();
    println!(
        "eksport: osób {}, relacji {}, plików {}, {:.1} MB, brakujących {} ({:?})",
        r.persons,
        r.relationships,
        r.files,
        r.bytes as f64 / 1_048_576.0,
        r.missing.len(),
        t0.elapsed()
    );
    for m in r.missing.iter().take(3) {
        println!("  brak: {m}");
    }

    let dst = Path::new(&a[5]);
    std::fs::create_dir_all(dst).unwrap();
    let db2 = Db::open(&dst.join("genea.sqlite")).unwrap();
    let t1 = std::time::Instant::now();
    let i = genea_sync::import_tree(&db2, dst, Path::new(&a[4]), None).unwrap();
    println!("import: drzewo „{}”, osób {}, plików {}, katalog {} ({:?})", i.tree_name, i.persons, i.files, i.folder, t1.elapsed());
    let n = |t: &str| db2.raw_rows(t).unwrap().iter().filter(|r| r.deleted_at.is_none()).count();
    let o = |t: &str| db.raw_rows(t).unwrap().iter().filter(|r| r.deleted_at.is_none()).count();
    for t in ["persons", "relationships", "events", "residences", "media_files", "sources", "event_participants", "research_log"] {
        println!("  {t}: kopia {} (cała baza źródłowa {})", n(t), o(t));
    }
}
