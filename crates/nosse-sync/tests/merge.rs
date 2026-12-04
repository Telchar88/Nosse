// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use std::fs;
use std::path::{Path, PathBuf};

use nosse_core::{folders, MediaFile, Person, Residence};
use nosse_db::Db;
use nosse_sync::{export_genpak, import_full, Decisions, SyncSession};
use sha2::{Digest, Sha256};
use uuid::Uuid;

struct Site {
    dir: PathBuf,
    db: Db,
}

impl Site {
    fn open(dir: &Path) -> Site {
        Site { dir: dir.to_path_buf(), db: Db::open(&dir.join("genea.sqlite")).unwrap() }
    }
    fn export(&self, name: &str) -> PathBuf {
        let out = self.dir.join(format!("{name}.genpak"));
        let _ = fs::remove_file(&out);
        export_genpak(&self.db, &self.dir, &out).unwrap();
        out
    }
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// Side A: a tree, Jan with a file and a residence, Ewa. Returns (A, Jan's id, the residence id).
fn site_a(root: &Path) -> (Site, Person, Uuid) {
    let dir = root.join("A");
    fs::create_dir_all(&dir).unwrap();
    let a = Site::open(&dir);
    let tree = a.db.create_tree("Drzewo").unwrap();
    let mut jan = Person::new("Jan", "Kowalski");
    jan.birth_year = Some(1900);
    a.db.insert_person(&jan).unwrap();
    let ewa = Person::new("Ewa", "Nowak");
    a.db.insert_person(&ewa).unwrap();
    for p in [&jan, &ewa] {
        let rel = folders::to_db_path(&folders::create_person_folders(&dir, "Drzewo", &p.first_name, &p.last_name, p.birth_year).unwrap());
        a.db.add_person_to_tree(tree.id, p.id, &rel).unwrap();
    }
    let rel = folders::to_db_path(&folders::person_relative_path("Jan", "Kowalski", Some(1900)));
    let path = format!("Drzewo/{rel}/zdjecia/portret.jpg");
    fs::write(dir.join(&path), b"JPEG").unwrap();
    a.db.add_media_file(&MediaFile {
        id: Uuid::now_v7(),
        person_id: jan.id,
        file_path: path,
        kind: "Photo".into(),
        description: "p".into(),
        date: String::new(),
        certificate_type: "None".into(),
        sha256: sha(b"JPEG"),
        size: 4,
    })
    .unwrap();
    let res_id = Uuid::now_v7();
    a.db.save_residence(&Residence {
        id: res_id,
        person_id: jan.id,
        street: String::new(),
        house_number: String::new(),
        flat_number: String::new(),
        city: "Kraków".into(),
        region: String::new(),
        country: "Polska".into(),
        latitude: Some(50.06),
        longitude: Some(19.94),
        date_from: "1920".into(),
        date_to: String::new(),
        reason: "Birth".into(),
        ..Default::default()
    })
    .unwrap();
    (a, jan, res_id)
}

/// B = a full import of the package from A (with the sync starting point).
fn site_b(root: &Path, a: &Site) -> Site {
    let pack = a.export("start");
    let dir = root.join("B");
    import_full(&pack, &dir, &dir).unwrap();
    Site::open(&dir)
}

fn plan_of(b: &Site, pack: &Path) -> nosse_sync::SyncPlan {
    SyncSession::open(pack).unwrap().plan(&b.db).unwrap()
}

#[test]
fn po_imporcie_nie_ma_roznic() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, _, _) = site_a(tmp.path());
    let b = site_b(tmp.path(), &a);
    let plan = plan_of(&b, &a.export("p1"));
    assert!(plan.has_base);
    assert!(plan.records.is_empty(), "{:?}", plan.records.iter().map(|r| &r.label).collect::<Vec<_>>());
}

#[test]
fn zmiana_tylko_po_jednej_stronie_i_nowe_rekordy_z_plikiem() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, jan, _) = site_a(tmp.path());
    let b = site_b(tmp.path(), &a);

    // A: changes Jan's note and adds a new person with a file
    let mut j = a.db.get_person(jan.id).unwrap().unwrap();
    j.notes = "notatka z A".into();
    a.db.update_person(&j).unwrap();
    let tree = a.db.list_trees().unwrap()[0].clone();
    let nowy = Person::new("Adam", "Zieliński");
    a.db.insert_person(&nowy).unwrap();
    let rel = folders::to_db_path(&folders::create_person_folders(&a.dir, "Drzewo", "Adam", "Zieliński", None).unwrap());
    a.db.add_person_to_tree(tree.id, nowy.id, &rel).unwrap();
    let fpath = format!("{rel}/dokumenty/akt.pdf");
    fs::write(a.dir.join(&fpath), b"PDF!").unwrap();
    a.db.add_media_file(&MediaFile {
        id: Uuid::now_v7(),
        person_id: nowy.id,
        file_path: fpath.clone(),
        kind: "Document".into(),
        description: "akt".into(),
        date: String::new(),
        certificate_type: "BirthCertificate".into(),
        sha256: sha(b"PDF!"),
        size: 4,
    })
    .unwrap();
    // B: zmienia inne pole u siebie (miejsce urodzenia) — bez konfliktu
    let mut jb = b.db.get_person(jan.id).unwrap().unwrap();
    jb.birth_place = "Wieliczka".into();
    b.db.update_person(&jb).unwrap();

    let pack = a.export("p2");
    let sess = SyncSession::open(&pack).unwrap();
    let plan = sess.plan(&b.db).unwrap();
    let kinds: Vec<_> = plan.records.iter().map(|r| format!("{}:{}", r.table, r.kind)).collect();
    assert!(kinds.contains(&"persons:remote_changed".to_string()), "{kinds:?}");
    assert!(kinds.contains(&"persons:remote_only".to_string()));
    assert!(kinds.contains(&"media_files:remote_only".to_string()));
    assert!(kinds.contains(&"tree_persons:remote_only".to_string()));

    let rep = sess.apply(&b.db, &b.dir, &Decisions::default()).unwrap();
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    assert_eq!(rep.files_copied, 1);
    assert_eq!(fs::read(b.dir.join(&fpath)).unwrap(), b"PDF!");
    let merged = b.db.get_person(jan.id).unwrap().unwrap();
    assert_eq!((merged.notes.as_str(), merged.birth_place.as_str()), ("notatka z A", "Wieliczka")); // obie zmiany zachowane
    assert!(b.db.get_person(nowy.id).unwrap().is_some());
    assert!(b.dir.join(&rel).join("inne").is_dir());

    // after merging, the same package yields no more changes to apply from the package (B's local change remains)
    let plan2 = plan_of(&b, &pack);
    assert!(
        plan2.records.iter().all(|r| r.kind == "local_changed" || r.kind == "local_only"),
        "{:?}",
        plan2.records.iter().map(|r| (&r.label, &r.kind)).collect::<Vec<_>>()
    );
    // the other side: B exports, A sees B's change and the new records do not come back as a conflict
    let back = b.export("back");
    let plan3 = SyncSession::open(&back).unwrap().plan(&a.db).unwrap();
    let jan_diff = plan3.records.iter().find(|r| r.table == "persons").unwrap();
    assert_eq!(jan_diff.kind, "remote_changed");
}

#[test]
fn konflikt_wymaga_decyzji_i_stosuje_wybor() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, jan, _) = site_a(tmp.path());
    let b = site_b(tmp.path(), &a);
    let mut ja = a.db.get_person(jan.id).unwrap().unwrap();
    ja.birth_place = "Kraków".into();
    ja.notes = "A".into();
    a.db.update_person(&ja).unwrap();
    let mut jb = b.db.get_person(jan.id).unwrap().unwrap();
    jb.birth_place = "Wieliczka".into();
    jb.death_place = "Gdów".into();
    b.db.update_person(&jb).unwrap();

    let pack = a.export("p");
    let sess = SyncSession::open(&pack).unwrap();
    let plan = sess.plan(&b.db).unwrap();
    let rec = plan.records.iter().find(|r| r.table == "persons").unwrap();
    assert_eq!(rec.kind, "conflict");
    let conflicts: Vec<_> = rec.fields.iter().filter(|f| f.resolution == "conflict").map(|f| f.field.as_str()).collect();
    assert_eq!(conflicts, ["birth_place"]); // only the field changed on both sides
                                            // without a decision: an error, nothing saved
    assert!(sess.apply(&b.db, &b.dir, &Decisions::default()).is_err());
    assert_eq!(b.db.get_person(jan.id).unwrap().unwrap().notes, "");

    let mut d = Decisions::default();
    d.choices.insert(format!("{}:birth_place", rec.key), "remote".into());
    sess.apply(&b.db, &b.dir, &d).unwrap();
    let got = b.db.get_person(jan.id).unwrap().unwrap();
    assert_eq!((got.birth_place.as_str(), got.notes.as_str(), got.death_place.as_str()), ("Kraków", "A", "Gdów"));
}

#[test]
fn usuniecie_kontra_edycja_i_pomijanie() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, jan, res_id) = site_a(tmp.path());
    let b = site_b(tmp.path(), &a);
    // A usuwa miejsce, B je edytuje
    a.db.delete_residence(res_id).unwrap();
    let mut r = b.db.list_residences(jan.id).unwrap().remove(0);
    r.city = "Wieliczka".into();
    b.db.save_residence(&r).unwrap();

    let pack = a.export("p");
    let sess = SyncSession::open(&pack).unwrap();
    let plan = sess.plan(&b.db).unwrap();
    let rec = plan.records.iter().find(|r| r.table == "residences").unwrap();
    assert_eq!(rec.kind, "conflict");
    assert!(rec.fields.iter().any(|f| f.field == "deleted" && f.resolution == "conflict"));
    // skipping a record: no error despite the unresolved conflict, no changes
    let mut skip = Decisions::default();
    skip.skip.push(rec.key.clone());
    let rep = sess.apply(&b.db, &b.dir, &skip).unwrap();
    assert_eq!(rep.skipped, 1);
    assert_eq!(b.db.list_residences(jan.id).unwrap().len(), 1);
    // the skipped record still differs at the next comparison
    assert!(plan_of(&b, &pack).records.iter().any(|r| r.table == "residences" && r.kind == "conflict"));
    // choosing "remote": the residence disappears
    let mut d = Decisions::default();
    d.choices.insert(format!("{}:deleted", rec.key), "remote".into());
    d.choices.insert(format!("{}:city", rec.key), "local".into());
    sess.apply(&b.db, &b.dir, &d).unwrap();
    assert!(b.db.list_residences(jan.id).unwrap().is_empty());
}

#[test]
fn bez_stanu_bazowego_roznice_to_konflikty_i_ta_sama_baza_jest_odrzucona() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, jan, _) = site_a(tmp.path());
    // B = a copy of A's database file (no exchange), so no base state
    let dir_b = tmp.path().join("B");
    fs::create_dir_all(&dir_b).unwrap();
    a.db.backup_to(&dir_b.join("genea.sqlite")).unwrap();
    let b = Site::open(&dir_b);
    // the same database identity (db_id copied): rejected
    let pack = a.export("p");
    assert!(SyncSession::open(&pack).unwrap().plan(&b.db).is_err());
    // a different identity: a difference without a base = a conflict
    b.db.set_meta("db_id", &Uuid::now_v7().to_string()).unwrap();
    let mut j = a.db.get_person(jan.id).unwrap().unwrap();
    j.notes = "x".into();
    a.db.update_person(&j).unwrap();
    let plan = plan_of(&b, &a.export("p2"));
    assert!(!plan.has_base);
    assert_eq!(plan.records.iter().find(|r| r.table == "persons").unwrap().kind, "conflict");
}

#[test]
fn powiazanie_dodane_niezaleznie_nie_dubluje_sie() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, jan, _) = site_a(tmp.path());
    let b = site_b(tmp.path(), &a);
    let ewa_id = a.db.list_persons(a.db.list_trees().unwrap()[0].id).unwrap().into_iter().find(|p| p.first_name == "Ewa").unwrap().id;
    // both places add the same marriage (different relationship UUIDs)
    a.db.add_relationship(jan.id, ewa_id, nosse_core::RelationKind::Spouse).unwrap();
    b.db.add_relationship(ewa_id, jan.id, nosse_core::RelationKind::Spouse).unwrap();
    let pack = a.export("p");
    let sess = SyncSession::open(&pack).unwrap();
    let plan = sess.plan(&b.db).unwrap();
    assert_eq!(plan.counts.iter().find(|c| c.table == "relationships").unwrap().duplicates, 1);
    sess.apply(&b.db, &b.dir, &Decisions::default()).unwrap();
    assert_eq!(b.db.family_of(jan.id).unwrap().iter().filter(|m| m.role == "spouse").count(), 1);
}
