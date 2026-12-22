// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use std::fs;

use nosse_core::{folders, MediaFile, Person};
use nosse_db::Db;
use uuid::Uuid;

fn add_media(db: &Db, p: &Person, path: &str, kind: &str) {
    db.add_media_file(&MediaFile {
        id: Uuid::now_v7(),
        person_id: p.id,
        file_path: path.into(),
        kind: kind.into(),
        description: String::new(),
        date: String::new(),
        certificate_type: "None".into(),
        sha256: "x".into(),
        size: 1,
    })
    .unwrap();
}

#[test]
fn naprawy_kontroli_plikow_dzialaja_pojedynczo_i_nie_niszcza() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path();
    let db = Db::open(&data.join("genea.sqlite")).unwrap();
    let tree = db.create_tree("Drzewo").unwrap();
    let p = Person::new("Jan", "Nowak");
    db.insert_person(&p).unwrap();
    let rel = folders::to_db_path(&folders::create_person_folders(data, &tree.folder, "Jan", "Nowak", Some(1900)).unwrap());
    db.add_person_to_tree(tree.id, p.id, &rel).unwrap();
    let issues = |db: &Db| db.file_check(tree.id, data).unwrap();
    let has = |db: &Db, code: &str| issues(db).into_iter().find(|i| i.code == code);

    // --- a file outside the person's folder ---
    fs::create_dir_all(data.join("Obce/dokumenty")).unwrap();
    fs::write(data.join("Obce/dokumenty/akt.pdf"), b"PDF").unwrap();
    add_media(&db, &p, "Obce/dokumenty/akt.pdf", "Document");
    let mut source = nosse_core::facts::SourceRecord {
        id: Uuid::now_v7(),
        name: "Akt".into(),
        kind: "Document".into(),
        file_path: "Obce/dokumenty/akt.pdf".into(),
        url: String::new(),
        notes: String::new(),
        person_id: Some(p.id),
        repository: String::new(),
        reference: String::new(),
        accessed_at: String::new(),
    };
    db.save_source(&source).unwrap();
    source.id = Uuid::now_v7();
    source.file_path = "E:/skany/akt.pdf".into(); // a scan outside the data directory: never touched
    db.save_source(&source).unwrap();
    let source_paths = |db: &Db| {
        let mut v: Vec<String> = db.list_sources().unwrap().into_iter().map(|s| s.source.file_path).collect();
        v.sort();
        v
    };
    let i = has(&db, "file_outside_folder").expect("wykryty");
    let msg = db.repair_file_issue(tree.id, p.id, i.code, &i.args, data).unwrap();
    assert!(msg.starts_with("Przeniesiono"));
    assert!(data.join(format!("{rel}/dokumenty/akt.pdf")).is_file());
    assert!(!data.join("Obce/dokumenty/akt.pdf").exists());
    assert_eq!(source_paths(&db), ["Drzewo/Nowak/Nowak_Jan_1900/dokumenty/akt.pdf", "E:/skany/akt.pdf"]);
    assert!(has(&db, "file_outside_folder").is_none());
    // repairing the same (stale) item again is refused
    assert!(db.repair_file_issue(tree.id, p.id, "file_outside_folder", &i.args, data).is_err());

    // a file shared with another person is COPIED (the other person does not lose theirs)
    let q = Person::new("Ewa", "Inna");
    db.insert_person(&q).unwrap();
    fs::write(data.join("Obce/wspolny.jpg"), b"JPG").unwrap();
    add_media(&db, &p, "Obce/wspolny.jpg", "Photo");
    add_media(&db, &q, "Obce/wspolny.jpg", "Photo");
    let i = has(&db, "file_outside_folder").unwrap();
    assert!(db.repair_file_issue(tree.id, p.id, i.code, &i.args, data).unwrap().starts_with("Skopiowano"));
    assert!(data.join("Obce/wspolny.jpg").is_file());
    assert!(data.join(format!("{rel}/zdjecia/wspolny.jpg")).is_file());

    // --- a missing folder ---
    fs::remove_dir_all(data.join(&rel)).unwrap();
    assert!(has(&db, "folder_missing").is_some());
    db.repair_file_issue(tree.id, p.id, "folder_missing", &[], data).unwrap();
    assert!(data.join(format!("{rel}/inne")).is_dir());

    // --- a stale folder name: a rename + file paths ---
    fs::write(data.join(format!("{rel}/dokumenty/a.pdf")), b"A").unwrap();
    add_media(&db, &p, &format!("{rel}/dokumenty/a.pdf"), "Document");
    let mut p2 = db.get_person(p.id).unwrap().unwrap();
    p2.last_name = "Kowalski".into();
    db.update_person(&p2).unwrap();
    let i = has(&db, "folder_name_stale").expect("nieaktualna nazwa");
    db.repair_file_issue(tree.id, p.id, i.code, &i.args, data).unwrap();
    let new_rel = i.args[1].clone();
    assert!(data.join(&new_rel).join("dokumenty/a.pdf").is_file());
    assert!(!data.join(&rel).exists());
    assert!(source_paths(&db).contains(&format!("{new_rel}/dokumenty/akt.pdf")), "źródło idzie za folderem");
    assert!(db.list_media_files().unwrap().iter().any(|m| m.person_id == p.id && m.file_path == format!("{new_rel}/dokumenty/a.pdf")));
    assert!(has(&db, "folder_name_stale").is_none());

    // the target is occupied -> refusal, nothing touched
    let mut p3 = db.get_person(p.id).unwrap().unwrap();
    p3.last_name = "Zajety".into();
    db.update_person(&p3).unwrap();
    let i = has(&db, "folder_name_stale").unwrap();
    fs::create_dir_all(data.join(&i.args[1])).unwrap();
    assert!(db.repair_file_issue(tree.id, p.id, i.code, &i.args, data).is_err());
    assert!(data.join(&new_rel).is_dir());

    // niewspierane problemy
    assert!(db.repair_file_issue(tree.id, p.id, "file_missing", &[], data).is_err());
}
