// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use nosse_db::{BookmarkRecord, Db};
use uuid::Uuid;

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn ksiega_zaklada_sie_odswieza_i_pamieta_miejsce_a_zakladka_stop_jest_jedna() {
    let db = Db::open_in_memory().unwrap();
    let b = db.scan_book_open("D:/Ksiegi/M", "Lipnica M", &names(&["a1.jpg", "a2.jpg", "a10.jpg"])).unwrap();
    assert!(b.is_new);
    assert_eq!((b.files.len(), b.added, b.missing), (3, 0, 0));
    assert!(b.resume_file.is_none());

    db.scan_book_position(&b.id, "a2.jpg", 1).unwrap();

    // opening again: one file added, one vanished; the position from the previous session remembered
    let again = if cfg!(target_os = "linux") { "D:/Ksiegi/M" } else { "d:/ksiegi/m" };
    let b2 = db.scan_book_open(again, "inna nazwa", &names(&["a1.jpg", "a2.jpg", "a11.jpg"])).unwrap();
    assert_eq!(b2.id, b.id, "ta sama księga; w Windows wielkość liter w ścieżce bez znaczenia");
    assert!(!b2.is_new);
    assert_eq!((b2.added, b2.missing), (1, 1));
    assert_eq!(b2.resume_file.as_deref(), Some("a2.jpg"));
    assert_eq!(b2.name, "Lipnica M");
    assert_eq!(db.list_scan_books().unwrap().len(), 1);

    // bookmarks: Stop replaces the previous one, ToCheck ones accumulate
    let mk = |kind: &str, file: &str| BookmarkRecord {
        id: Uuid::now_v7(),
        book_id: b.id.clone(),
        file_name: file.into(),
        page: 1,
        kind: kind.into(),
        note: String::new(),
    };
    db.save_bookmark(&mk("Stop", "a1.jpg")).unwrap();
    db.save_bookmark(&mk("Stop", "a2.jpg")).unwrap();
    db.save_bookmark(&mk("ToCheck", "a1.jpg")).unwrap();
    db.save_bookmark(&mk("ToCheck", "a2.jpg")).unwrap();
    let list = db.list_bookmarks(&b.id).unwrap();
    assert_eq!(list.iter().filter(|x| x.kind == "Stop").count(), 1);
    assert_eq!(list.iter().find(|x| x.kind == "Stop").unwrap().file_name, "a2.jpg");
    assert_eq!(list.iter().filter(|x| x.kind == "ToCheck").count(), 2);
    assert!(db.save_bookmark(&mk("Inna", "x")).is_err());
    db.delete_bookmark(list[0].id).unwrap();
    assert_eq!(db.list_bookmarks(&b.id).unwrap().len(), 2);

    db.scan_book_rename(&b.id, "Nowa nazwa").unwrap();
    assert_eq!(db.list_scan_books().unwrap()[0].name, "Nowa nazwa");
    // on Linux a folder differing only in letter case is another book
    assert_eq!(db.scan_book_open("D:/Ksiegi/m", "m", &names(&["a1.jpg"])).unwrap().is_new, cfg!(target_os = "linux"));
}
