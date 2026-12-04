// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use std::fs;
use std::path::Path;

use nosse_core::{folders, MediaFile, Person};
use nosse_db::{Db, RawRow};
use nosse_sync::{export_tree, import_tree, read_tree_name};
use sha2::{Digest, Sha256};
use uuid::Uuid;

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn person_in(db: &Db, data: &Path, tree: &nosse_core::Tree, first: &str, last: &str, year: i32) -> (Person, String) {
    let p = Person::new(first, last);
    db.insert_person(&p).unwrap();
    let rel = folders::to_db_path(&folders::create_person_folders(data, &tree.folder, first, last, Some(year)).unwrap());
    db.add_person_to_tree(tree.id, p.id, &rel).unwrap();
    (p, rel)
}

fn live(db: &Db, table: &str) -> Vec<RawRow> {
    db.raw_rows(table).unwrap().into_iter().filter(|r| r.deleted_at.is_none()).collect()
}

fn relationship(db: &Db, a: Uuid, b: Uuid, kind: &str) {
    let fields = [
        ("person1_id", a.to_string()),
        ("person2_id", b.to_string()),
        ("kind", kind.to_string()),
        ("date", String::new()),
        ("place", String::new()),
        ("notes", String::new()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), Some(v)))
    .collect();
    db.raw_upsert(
        "relationships",
        &RawRow { id: Uuid::now_v7().to_string(), created_at: "t".into(), modified_at: "t".into(), deleted_at: None, fields },
    )
    .unwrap();
}

#[test]
fn kopia_drzewa_odtwarza_sie_jako_nowe_drzewo_z_plikami_i_powiazaniami() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("dane");
    fs::create_dir_all(&data).unwrap();
    let db = Db::open(&data.join("genea.sqlite")).unwrap();
    let tree = db.create_tree("Drzewo Wróblewskich").unwrap();
    let other = db.create_tree("Inne").unwrap();
    let (jan, rel) = person_in(&db, &data, &tree, "Jan", "Wróblewski", 1900);
    let (anna, _) = person_in(&db, &data, &tree, "Anna", "Nowak", 1905);
    let obcy = Person::new("Obcy", "Świadek");
    db.insert_person(&obcy).unwrap();
    db.add_person_to_tree(other.id, obcy.id, "").unwrap();

    let bytes = b"PDFDATA";
    let path = format!("{rel}/dokumenty/akt_ąę.pdf");
    fs::write(data.join(&path), bytes).unwrap();
    db.add_media_file(&MediaFile {
        id: Uuid::now_v7(),
        person_id: jan.id,
        file_path: path.clone(),
        kind: "Document".into(),
        description: "akt".into(),
        date: "1900".into(),
        certificate_type: "BirthCertificate".into(),
        sha256: sha(bytes),
        size: bytes.len() as u64,
    })
    .unwrap();
    relationship(&db, jan.id, anna.id, "Spouse");
    // a relationship to a person outside the tree does NOT go into the backup
    relationship(&db, obcy.id, jan.id, "ParentChild");

    let zip = tmp.path().join("kopia.zip");
    let rep = export_tree(&db, &data, tree.id, &zip).unwrap();
    assert_eq!((rep.persons, rep.relationships, rep.files, rep.missing.len()), (2, 1, 1, 0));
    assert!(export_tree(&db, &data, tree.id, &zip).is_err(), "nie nadpisuje istniejącego pliku");
    assert_eq!(read_tree_name(&zip).unwrap(), "Drzewo Wróblewskich");

    // 1. into the same database: a new tree alongside, nothing touched
    let r = import_tree(&db, &data, &zip, None).unwrap();
    assert_eq!(r.tree_name, "Drzewo Wróblewskich (z kopii)");
    assert_eq!((r.persons, r.files), (2, 1));
    assert_ne!(r.folder, tree.folder);
    assert_eq!(live(&db, "trees").len(), 3);
    assert_eq!(live(&db, "persons").len(), 5);
    let copied = db.list_media_files().unwrap().into_iter().find(|m| m.file_path.starts_with(&r.folder)).unwrap();
    assert!(copied.file_path.ends_with("dokumenty/akt_ąę.pdf"));
    assert_eq!(sha(&fs::read(data.join(&copied.file_path)).unwrap()), copied.sha256);
    assert_ne!(copied.person_id, jan.id);
    assert!(data.join(&path).is_file(), "oryginał nietknięty");
    // the marriage restored between the NEW people
    let new_ids: Vec<String> = db.list_persons(r.tree_id).unwrap().iter().map(|p| p.id.to_string()).collect();
    let spouses: Vec<_> =
        live(&db, "relationships").into_iter().filter(|x| new_ids.contains(x.fields["person1_id"].as_ref().unwrap())).collect();
    assert_eq!(spouses.len(), 1);
    assert!(new_ids.contains(spouses[0].fields["person2_id"].as_ref().unwrap()));

    // 2. into an empty database in another directory
    let data2 = tmp.path().join("dane2");
    fs::create_dir_all(&data2).unwrap();
    let db2 = Db::open(&data2.join("genea.sqlite")).unwrap();
    let r2 = import_tree(&db2, &data2, &zip, None).unwrap();
    assert_eq!(r2.tree_name, "Drzewo Wróblewskich");
    assert_eq!(r2.folder, tree.folder);
    assert_eq!(db2.list_persons(r2.tree_id).unwrap().len(), 2);
    assert!(data2.join(&path).is_file());

    // 3. a corrupted backup: bad hash -> error and no traces
    let bad = tmp.path().join("zla.zip");
    {
        use std::io::{Read, Write};
        let mut src = zip::ZipArchive::new(fs::File::open(&zip).unwrap()).unwrap();
        let mut out = zip::ZipWriter::new(fs::File::create(&bad).unwrap());
        for i in 0..src.len() {
            let mut e = src.by_index(i).unwrap();
            let mut buf = Vec::new();
            e.read_to_end(&mut buf).unwrap();
            if e.name().unwrap().ends_with(".pdf") {
                buf = b"ZEPSUTE".to_vec();
            }
            out.start_file(e.name().unwrap().to_string(), zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(&buf).unwrap();
        }
        out.finish().unwrap();
    }
    let data3 = tmp.path().join("dane3");
    fs::create_dir_all(&data3).unwrap();
    let db3 = Db::open(&data3.join("genea.sqlite")).unwrap();
    assert!(import_tree(&db3, &data3, &bad, None).is_err());
    assert!(db3.list_trees().unwrap().is_empty());
    assert!(!data3.join(&tree.folder).exists());
}
