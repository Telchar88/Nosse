// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use std::fs;
use std::io::Write;
use std::path::Path;

use nosse_core::{folders, MediaFile, Person};
use nosse_db::Db;
use nosse_sync::{export_genpak, import_full, read_manifest};
use sha2::{Digest, Sha256};
use uuid::Uuid;

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Builds a database with a tree, a person and two files (one with Polish characters in its name).
fn fixture(data_dir: &Path) -> (Db, Person) {
    fs::create_dir_all(data_dir).unwrap();
    let db = Db::open(&data_dir.join("genea.sqlite")).unwrap();
    let tree = db.create_tree("Drzewo Wróblewskich").unwrap();
    let p = Person::new("Józef", "Wróblewski");
    db.insert_person(&p).unwrap();
    let rel = folders::create_person_folders(data_dir, &tree.name, &p.first_name, &p.last_name, Some(1947)).unwrap();
    let rel = folders::to_db_path(&rel);
    db.add_person_to_tree(tree.id, p.id, &rel).unwrap();
    for (name, bytes) in [("zdjecia/portret.jpg", &b"JPEGDATA"[..]), ("dokumenty/akt_chrztu_ąę.pdf", &b"PDFDATA"[..])] {
        let path = format!("{rel}/{name}");
        fs::write(data_dir.join(&path), bytes).unwrap();
        db.add_media_file(&MediaFile {
            id: Uuid::now_v7(),
            person_id: p.id,
            file_path: path,
            kind: "Photo".into(),
            description: "opis".into(),
            date: "ok. 1950".into(),
            certificate_type: "None".into(),
            sha256: sha(bytes),
            size: bytes.len() as u64,
        })
        .unwrap();
    }
    (db, p)
}

#[test]
fn eksport_i_import_1_do_1() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    let dst = tmp.path().join("dst");
    let pack = tmp.path().join("kopia.genpak");
    let (db, p) = fixture(&src);

    let rep = export_genpak(&db, &src, &pack).unwrap();
    assert_eq!((rep.files, rep.missing.len(), rep.hash_mismatch.len()), (2, 0, 0));
    let man = read_manifest(&pack).unwrap();
    assert_eq!(man.source_db_id, db.db_id().unwrap().to_string());
    assert_eq!(man.file_count, 2);

    let imp = import_full(&pack, &dst, &dst).unwrap();
    assert_eq!(imp.files, 2);

    let db2 = Db::open(&dst.join("genea.sqlite")).unwrap();
    assert_eq!(db2.get_person(p.id).unwrap().unwrap(), p);
    assert_eq!(db2.list_media_files().unwrap(), db.list_media_files().unwrap());
    // the copy has its own identity but remembers its origin
    assert_ne!(db2.db_id().unwrap(), db.db_id().unwrap());
    assert_eq!(db2.get_meta("origin_db_id").unwrap().unwrap(), db.db_id().unwrap().to_string());
    for m in db2.list_media_files().unwrap() {
        assert_eq!(sha(&fs::read(dst.join(&m.file_path)).unwrap()), m.sha256);
    }
    assert!(dst.join("Drzewo Wróblewskich/Wróblewski/Wróblewski_Józef_1947/inne").is_dir());
}

#[test]
fn import_odmawia_gdy_baza_istnieje() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    let pack = tmp.path().join("a.genpak");
    let (db, _) = fixture(&src);
    export_genpak(&db, &src, &pack).unwrap();
    assert!(import_full(&pack, &src, &src).is_err());
}

#[test]
fn eksport_zglasza_brakujace_i_uszkodzone() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    let (db, _) = fixture(&src);
    let files = db.list_media_files().unwrap();
    fs::remove_file(src.join(&files[0].file_path)).unwrap();
    fs::write(src.join(&files[1].file_path), b"ZMIENIONE").unwrap();
    let rep = export_genpak(&db, &src, &tmp.path().join("b.genpak")).unwrap();
    assert_eq!(rep.missing.len(), 1);
    assert_eq!(rep.hash_mismatch.len(), 1);
}

#[test]
fn import_odrzuca_ucieczke_poza_katalog() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    let (db, _) = fixture(&src);
    // a database with a poisoned file path
    let p = Person::new("X", "Y");
    db.insert_person(&p).unwrap();
    db.add_media_file(&MediaFile {
        id: Uuid::now_v7(),
        person_id: p.id,
        file_path: "../../evil.txt".into(),
        kind: "Other".into(),
        description: String::new(),
        date: String::new(),
        certificate_type: "None".into(),
        sha256: sha(b"x"),
        size: 1,
    })
    .unwrap();
    let res = export_genpak(&db, &src, &tmp.path().join("c.genpak"));
    assert!(res.is_err());
}

#[test]
fn import_odrzuca_uszkodzona_paczke() {
    let tmp = tempfile::tempdir().unwrap();
    let bad = tmp.path().join("bad.genpak");
    fs::File::create(&bad).unwrap().write_all(b"to nie jest zip").unwrap();
    assert!(read_manifest(&bad).is_err());
    assert!(import_full(&bad, &tmp.path().join("x"), &tmp.path().join("x")).is_err());
}
