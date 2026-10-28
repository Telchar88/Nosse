// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
// The tests build data step by step (Default + assignments) - clearer than a long struct-update literal.
#![allow(clippy::field_reassign_with_default)]

use genea_core::{Person, RelationKind};
use genea_db::{Db, SCHEMA_VERSION};

fn person(db: &Db, first: &str, last: &str) -> Person {
    let p = Person::new(first, last);
    db.insert_person(&p).unwrap();
    p
}

#[test]
fn migracje_ustawiaja_wersje() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
}

#[test]
fn migracje_sa_idempotentne_na_pliku() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("genea.sqlite");
    {
        let db = Db::open(&path).unwrap();
        db.create_tree("A").unwrap();
    }
    let db = Db::open(&path).unwrap();
    assert_eq!(db.list_trees().unwrap().len(), 1);
}

#[test]
fn osoba_w_wielu_drzewach() {
    let db = Db::open_in_memory().unwrap();
    let t1 = db.create_tree("Jeden").unwrap();
    let t2 = db.create_tree("Dwa").unwrap();
    let p = person(&db, "Jan", "Kowalski");
    db.add_person_to_tree(t1.id, p.id, "Jeden/Kowalski/Kowalski_Jan").unwrap();
    db.add_person_to_tree(t2.id, p.id, "Dwa/Kowalski/Kowalski_Jan").unwrap();
    db.add_person_to_tree(t2.id, p.id, "Dwa/Kowalski/Kowalski_Jan").unwrap(); // a repeat without an error
    assert_eq!(db.person_trees(p.id).unwrap().len(), 2);
    assert_eq!(db.list_persons(t1.id).unwrap().len(), 1);
}

#[test]
fn usuwanie_drzewa_odpina_wspoldzielone() {
    let mut db = Db::open_in_memory().unwrap();
    let t1 = db.create_tree("Jeden").unwrap();
    let t2 = db.create_tree("Dwa").unwrap();
    let wspolna = person(&db, "Anna", "Nowak");
    let tylko = person(&db, "Jan", "Nowak");
    db.add_person_to_tree(t1.id, wspolna.id, "").unwrap();
    db.add_person_to_tree(t2.id, wspolna.id, "").unwrap();
    db.add_person_to_tree(t1.id, tylko.id, "").unwrap();
    db.add_relationship(tylko.id, wspolna.id, RelationKind::ParentChild).unwrap();

    let (usuniete, odpiete) = db.delete_tree(t1.id).unwrap();
    assert_eq!((usuniete, odpiete), (1, 1));
    assert!(db.get_person(tylko.id).unwrap().is_none());
    assert!(db.get_person(wspolna.id).unwrap().is_some());
    assert_eq!(db.list_persons(t2.id).unwrap().len(), 1);
    assert!(db.person_relationships(wspolna.id).unwrap().is_empty());
    assert_eq!(db.list_trees().unwrap().len(), 1);
}

#[test]
fn relacje_bez_duplikatow() {
    let db = Db::open_in_memory().unwrap();
    let m = person(&db, "Jan", "K");
    let z = person(&db, "Ewa", "K");
    let a = db.add_relationship(m.id, z.id, RelationKind::Spouse).unwrap();
    let b = db.add_relationship(z.id, m.id, RelationKind::Spouse).unwrap();
    assert_eq!(a, b);
    assert!(db.add_relationship(m.id, m.id, RelationKind::Spouse).is_err());
    // parent–child is directed
    let c = db.add_relationship(m.id, z.id, RelationKind::ParentChild).unwrap();
    let d = db.add_relationship(z.id, m.id, RelationKind::ParentChild).unwrap();
    assert_ne!(c, d);
}

#[test]
fn edycja_zmienia_hash_i_dane() {
    let db = Db::open_in_memory().unwrap();
    let mut p = person(&db, "Jan", "K");
    p.birth_date = "ok. 1918".into();
    p.birth_year = Some(1918);
    db.update_person(&p).unwrap();
    let got = db.get_person(p.id).unwrap().unwrap();
    assert_eq!(got, p);
}

#[test]
fn nazwa_drzewa_unikalna() {
    let db = Db::open_in_memory().unwrap();
    db.create_tree("X").unwrap();
    assert!(db.create_tree("X").is_err());
    assert!(db.create_tree("  ").is_err());
}

#[test]
fn usuwanie_osoby_z_drzewa() {
    let mut db = Db::open_in_memory().unwrap();
    let t1 = db.create_tree("Jeden").unwrap();
    let t2 = db.create_tree("Dwa").unwrap();
    let wspolna = person(&db, "Anna", "N");
    let tylko = person(&db, "Jan", "N");
    db.add_person_to_tree(t1.id, wspolna.id, "").unwrap();
    db.add_person_to_tree(t2.id, wspolna.id, "").unwrap();
    db.add_person_to_tree(t1.id, tylko.id, "").unwrap();
    assert!(!db.remove_person_from_tree(t1.id, wspolna.id).unwrap());
    assert!(db.get_person(wspolna.id).unwrap().is_some());
    assert!(db.remove_person_from_tree(t1.id, tylko.id).unwrap());
    assert!(db.get_person(tylko.id).unwrap().is_none());
    db.set_folder_path(t2.id, wspolna.id, "Dwa/N/N_Anna").unwrap();
    assert_eq!(db.person_trees(wspolna.id).unwrap()[0].1, "Dwa/N/N_Anna");
}

#[test]
fn miejsca_zamieszkania_crud() {
    use genea_core::Residence;
    let db = Db::open_in_memory().unwrap();
    let p = person(&db, "Jan", "K");
    let mut r = Residence {
        id: uuid::Uuid::now_v7(),
        person_id: p.id,
        street: "Długa".into(),
        house_number: "12a".into(),
        flat_number: "3".into(),
        city: "Kraków".into(),
        region: "małopolskie".into(),
        country: "Polska".into(),
        latitude: Some(50.06),
        longitude: Some(19.94),
        date_from: "ok. 1920".into(),
        date_to: String::new(),
        reason: "Work".into(),
        year_from: Some(1920),
        year_to: None,
        reason_details: "do fabryki".into(),
        notes: "n".into(),
        source_id: Some(uuid::Uuid::now_v7()),
    };
    db.save_residence(&r).unwrap();
    assert_eq!(db.list_residences(p.id).unwrap(), vec![r.clone()]);
    r.city = "Warszawa".into();
    r.latitude = None;
    db.save_residence(&r).unwrap();
    assert_eq!(db.list_residences(p.id).unwrap(), vec![r.clone()]);
    db.delete_residence(r.id).unwrap();
    assert!(db.list_residences(p.id).unwrap().is_empty());
}

#[test]
fn pliki_osoby_edycja_i_usuwanie() {
    use genea_core::MediaFile;
    let db = Db::open_in_memory().unwrap();
    let p = person(&db, "Jan", "K");
    let m = MediaFile {
        id: uuid::Uuid::now_v7(),
        person_id: p.id,
        file_path: "D/K/K_Jan/dokumenty/a.pdf".into(),
        kind: "Document".into(),
        description: String::new(),
        date: String::new(),
        certificate_type: "None".into(),
        sha256: "ab".into(),
        size: 2,
    };
    db.add_media_file(&m).unwrap();
    db.update_media_meta(m.id, "Document", "Akt chrztu", "1900", "BirthCertificate").unwrap();
    let got = db.list_person_media(p.id).unwrap();
    assert_eq!((got[0].description.as_str(), got[0].certificate_type.as_str()), ("Akt chrztu", "BirthCertificate"));
    db.delete_media(m.id).unwrap();
    assert!(db.list_person_media(p.id).unwrap().is_empty());
}

#[test]
fn licznik_aktow_liczy_unikatowe_pliki_w_drzewie() {
    use genea_core::MediaFile;
    let db = Db::open_in_memory().unwrap();
    let t = db.create_tree("T").unwrap();
    let (a, b) = (person(&db, "Jan", "K"), person(&db, "Anna", "K"));
    db.add_person_to_tree(t.id, a.id, "").unwrap();
    db.add_person_to_tree(t.id, b.id, "").unwrap();
    let mk = |pid, path: &str, cert: &str| MediaFile {
        id: uuid::Uuid::now_v7(),
        person_id: pid,
        file_path: path.into(),
        kind: "Document".into(),
        description: String::new(),
        date: String::new(),
        certificate_type: cert.into(),
        sha256: "x".into(),
        size: 1,
    };
    // the same record for two people = 1; an ordinary document does not count; a record of a person outside the tree does not count
    db.add_media_file(&mk(a.id, "T/K/K_Jan/dokumenty/Akt.jpg", "BirthCertificate")).unwrap();
    db.add_media_file(&mk(b.id, "T/K/K_Anna/dokumenty/akt.JPG", "BirthCertificate")).unwrap();
    db.add_media_file(&mk(a.id, "T/K/K_Jan/dokumenty/inny.pdf", "None")).unwrap();
    let obca = person(&db, "Obca", "X");
    db.add_media_file(&mk(obca.id, "X/akt2.jpg", "DeathCertificate")).unwrap();
    let st = db.media_stats(t.id).unwrap();
    assert_eq!((st.certificates, st.photos, st.documents), (1, 0, 2)); // a record (2 copies = 1 file) + other.pdf; all of type Document
}

fn named(db: &Db, first: &str, last: &str, gender: genea_core::Gender, year: Option<i32>) -> Person {
    let mut p = Person::new(first, last);
    p.gender = gender;
    p.birth_year = year;
    db.insert_person(&p).unwrap();
    p
}

#[test]
fn rodzina_rodzice_malzonkowie_dzieci() {
    use genea_core::{Gender::*, Relation};
    let db = Db::open_in_memory().unwrap();
    let ja = named(&db, "Jan", "K", Male, Some(1950));
    let ojciec = named(&db, "Adam", "K", Male, Some(1920));
    let matka = named(&db, "Ewa", "N", Female, Some(1925));
    let zona = named(&db, "Maria", "K", Female, Some(1952));
    let syn = named(&db, "Piotr", "K", Male, Some(1980));
    let corka = named(&db, "Anna", "K", Female, Some(1975));
    db.link_relative(ja.id, matka.id, Relation::Mother, None).unwrap();
    db.link_relative(ja.id, ojciec.id, Relation::Father, None).unwrap();
    db.link_relative(ja.id, zona.id, Relation::Wife, None).unwrap();
    db.link_relative(ja.id, syn.id, Relation::Son, Some(zona.id)).unwrap();
    db.link_relative(ja.id, corka.id, Relation::Daughter, Some(zona.id)).unwrap();

    let fam = db.family_of(ja.id).unwrap();
    let names: Vec<_> = fam.iter().map(|m| format!("{}:{}", m.role, m.person.first_name)).collect();
    // father before mother, children by birth year (Anna 1975 before Piotr 1980)
    assert_eq!(names, ["parent:Adam", "parent:Ewa", "spouse:Maria", "child:Anna", "child:Piotr"]);
    // the child's other parent got the same link
    let fam_zony = db.family_of(zona.id).unwrap();
    assert_eq!(fam_zony.iter().filter(|m| m.role == "child").count(), 2);
    // marriage: the husband is person 1
    let rel = db.person_relationships(zona.id).unwrap().into_iter().find(|r| r.1 == genea_core::RelationKind::Spouse).unwrap();
    assert_eq!((rel.2, rel.3), (ja.id, zona.id));
}

#[test]
fn rodzina_walidacja() {
    use genea_core::{Gender::*, Relation};
    let db = Db::open_in_memory().unwrap();
    let a = named(&db, "A", "X", Male, None);
    let b = named(&db, "B", "X", Male, None);
    let c = named(&db, "C", "X", Female, None);
    let d = named(&db, "D", "X", Male, None);
    // with themselves
    assert!(db.link_relative(a.id, a.id, Relation::Father, None).is_err());
    // a loop: b is a's father, so a cannot be b's father or an ancestor of b
    db.link_relative(a.id, b.id, Relation::Father, None).unwrap();
    assert!(db.link_relative(b.id, a.id, Relation::Father, None).is_err());
    assert!(db.link_relative(a.id, b.id, Relation::Son, None).is_err());
    // the grandfather is an ancestor too
    db.link_relative(b.id, c.id, Relation::Mother, None).unwrap();
    assert!(db.link_relative(c.id, a.id, Relation::Mother, None).is_err());
    // at most two parents
    let e = named(&db, "E", "X", Female, None);
    db.link_relative(a.id, e.id, Relation::Mother, None).unwrap();
    assert!(db.link_relative(a.id, d.id, Relation::Father, None).is_err());
    // repeating an existing link is safe
    db.link_relative(a.id, e.id, Relation::Mother, None).unwrap();
    assert_eq!(db.family_of(a.id).unwrap().iter().filter(|m| m.role == "parent").count(), 2);
    // a child with another parent who would exceed the limit
    let kid = named(&db, "K", "X", Male, None);
    db.link_relative(kid.id, b.id, Relation::Father, None).unwrap();
    db.link_relative(kid.id, c.id, Relation::Mother, None).unwrap();
    assert!(db.link_relative(d.id, kid.id, Relation::Son, Some(e.id)).is_err());
}

#[test]
fn malzenstwo_data_i_miejsce_oraz_usuniecie() {
    use genea_core::{Gender::*, Relation};
    let db = Db::open_in_memory().unwrap();
    let m = named(&db, "Jan", "K", Male, None);
    let z = named(&db, "Ewa", "N", Female, None);
    db.link_relative(m.id, z.id, Relation::Wife, None).unwrap();
    let rel = db.family_of(m.id).unwrap()[0].relationship_id;
    db.update_relationship(rel, "12 maja 1948", "Kraków", "").unwrap();
    let got = &db.family_of(m.id).unwrap()[0];
    assert_eq!((got.date.as_str(), got.place.as_str()), ("12 maja 1948", "Kraków"));
    db.remove_relationship(rel).unwrap();
    assert!(db.family_of(m.id).unwrap().is_empty());
}

#[test]
fn adresy_urodzenia_i_zgonu_zapisuja_sie_i_wchodza_do_skrotu() {
    let db = Db::open_in_memory().unwrap();
    let mut p = person(&db, "Jan", "Kowalski");
    let h0 = p.content_hash();
    p.birth_street = "Długa".into();
    p.birth_house_number = "12a".into();
    p.birth_flat_number = "3".into();
    p.death_street = "Krótka".into();
    p.death_house_number = "7".into();
    p.death_cemetery = "Rakowicki".into();
    assert_ne!(h0, p.content_hash());
    db.update_person(&p).unwrap();
    let got = db.get_person(p.id).unwrap().unwrap();
    assert_eq!(got, p);
    assert_eq!((got.birth_street.as_str(), got.death_house_number.as_str()), ("Długa", "7"));
}
#[test]
fn fakty_zdarzenia_uczestnicy_zrodla() {
    use genea_core::facts::*;
    let db = Db::open_in_memory().unwrap();
    let jan = person(&db, "Jan", "Kowalski");
    let chrzestny = person(&db, "Piotr", "Nowak");
    // a source
    let src = SourceRecord {
        id: uuid::Uuid::now_v7(),
        name: "Akt chrztu 1890".into(),
        kind: "Document".into(),
        file_path: String::new(),
        url: String::new(),
        notes: String::new(),
        person_id: Some(jan.id),
        repository: "AD Kraków".into(),
        reference: "sygn. 12".into(),
        accessed_at: "2026".into(),
    };
    db.save_source(&src).unwrap();
    assert!(db.save_source(&SourceRecord { name: " ".into(), ..src.clone() }).is_err());
    // an event with participants: a person from the database + just a name + an empty row (skipped)
    let ev = EventRecord {
        id: uuid::Uuid::now_v7(),
        person_id: jan.id,
        kind: "Baptism".into(),
        date: "1890".into(),
        place: "Lipnica".into(),
        notes: "n".into(),
        source_id: Some(src.id),
    };
    let parts = vec![
        ParticipantRecord { id: None, role: "Godfather".into(), person_id: Some(chrzestny.id), name: String::new(), notes: String::new() },
        ParticipantRecord { id: None, role: "Godmother".into(), person_id: None, name: "Maria Zięba".into(), notes: String::new() },
        ParticipantRecord { id: None, role: "Other".into(), person_id: None, name: "  ".into(), notes: String::new() },
    ];
    db.save_event(&ev, &parts).unwrap();
    assert!(db.save_event(&EventRecord { kind: " ".into(), ..ev.clone() }, &[]).is_err());
    let facts = db.person_facts(jan.id).unwrap();
    assert_eq!(facts.facts.len(), 1);
    let f = &facts.facts[0];
    assert_eq!((f.kind.as_str(), f.source_name.as_str(), f.participants.len()), ("Baptism", "Akt chrztu 1890", 2));
    assert_eq!(f.participants[0].name, "Nowak Piotr"); // a person from the database expanded to a name
    assert_eq!(f.participants[1].name, "Maria Zięba");
    assert_eq!((facts.birth_badge.as_str(), facts.death_badge.as_str()), ("source", ""));
    // editing: changing participants replaces the previous ones, does not duplicate
    db.save_event(&EventRecord { place: "Kraków".into(), ..ev.clone() }, &parts[..1]).unwrap();
    let f = &db.person_facts(jan.id).unwrap().facts[0];
    assert_eq!((f.place.as_str(), f.participants.len()), ("Kraków", 1));
    // death: a marker with a source only from burial when there is no death
    let burial = EventRecord {
        id: uuid::Uuid::now_v7(),
        person_id: jan.id,
        kind: "Burial".into(),
        date: String::new(),
        place: String::new(),
        notes: String::new(),
        source_id: Some(src.id),
    };
    db.save_event(&burial, &[]).unwrap();
    assert_eq!(db.person_facts(jan.id).unwrap().death_badge, "source");
    db.save_event(&EventRecord { id: uuid::Uuid::now_v7(), kind: "Death".into(), source_id: None, ..burial.clone() }, &[]).unwrap();
    assert_eq!(db.person_facts(jan.id).unwrap().death_badge, ""); // there is a death without a source, burial does not count
                                                                  // the source list: a use counter and the author
    let list = db.list_sources().unwrap();
    assert_eq!((list[0].uses, list[0].person_name.as_str()), (2, "Kowalski Jan"));
    // deleting a source detaches it from facts
    db.delete_source(src.id).unwrap();
    assert!(db.list_sources().unwrap().is_empty());
    assert!(db.person_facts(jan.id).unwrap().facts.iter().all(|f| f.source_id.is_none() && f.source_name.is_empty()));
    // deleting an event
    db.delete_event(ev.id).unwrap();
    assert_eq!(db.person_facts(jan.id).unwrap().facts.len(), 2);
}

#[test]
fn malzenstwo_zrodlo_i_swiadkowie() {
    use genea_core::facts::*;
    let db = Db::open_in_memory().unwrap();
    let t = db.create_tree("T").unwrap();
    let (a, b, w) = (
        named(&db, "Jan", "K", genea_core::Gender::Male, None),
        named(&db, "Anna", "N", genea_core::Gender::Female, None),
        person(&db, "Wit", "W"),
    );
    for p in [&a, &b, &w] {
        db.add_person_to_tree(t.id, p.id, "").unwrap();
    }
    db.link_relative(a.id, b.id, genea_core::Relation::Wife, None).unwrap();
    let rel = db.family_of(a.id).unwrap().into_iter().find(|m| m.role == "spouse").unwrap().relationship_id;
    let src = SourceRecord {
        id: uuid::Uuid::now_v7(),
        name: "Akt ślubu".into(),
        kind: "Document".into(),
        file_path: String::new(),
        url: String::new(),
        notes: String::new(),
        person_id: None,
        repository: String::new(),
        reference: String::new(),
        accessed_at: String::new(),
    };
    db.save_source(&src).unwrap();
    let wit = ParticipantRecord { id: None, role: "Witness".into(), person_id: Some(w.id), name: String::new(), notes: String::new() };
    db.save_marriage(rel, "1915", "Lipnica", "u", Some(src.id), &[wit]).unwrap();
    let m = db.person_facts(a.id).unwrap().facts.into_iter().find(|f| f.owner == "marriage").unwrap();
    assert_eq!((m.date.as_str(), m.source_name.as_str(), m.participants.len()), ("1915", "Akt ślubu", 1));
    assert_eq!(m.other_person.unwrap().name, "N Anna");
    // the other side of the marriage sees the same data
    let m2 = db.person_facts(b.id).unwrap().facts.into_iter().find(|f| f.owner == "marriage").unwrap();
    assert_eq!(m2.participants[0].name, "W Wit");
}
#[test]
fn imiona_rodzicow_do_kolumn_listy() {
    let db = Db::open_in_memory().unwrap();
    let t = db.create_tree("T").unwrap();
    let ojciec = named(&db, "Józef Antoni", "K", genea_core::Gender::Male, None);
    let matka = named(&db, "Maria", "K", genea_core::Gender::Female, None);
    let dziecko = named(&db, "Jan", "K", genea_core::Gender::Male, None);
    let sierota = named(&db, "Ewa", "K", genea_core::Gender::Female, None);
    for p in [&ojciec, &matka, &dziecko, &sierota] {
        db.add_person_to_tree(t.id, p.id, "").unwrap();
    }
    db.link_relative(dziecko.id, ojciec.id, genea_core::Relation::Father, None).unwrap();
    db.link_relative(dziecko.id, matka.id, genea_core::Relation::Mother, None).unwrap();
    let names = db.parent_names(t.id).unwrap();
    let jan = names.iter().find(|n| n.person_id == dziecko.id).unwrap();
    assert_eq!((jan.father.as_str(), jan.mother.as_str()), ("Józef", "Maria")); // only the first name
    assert!(names.iter().all(|n| n.person_id != sierota.id)); // without parents — no entry
}
#[test]
fn kontrola_danych_wykrywa_sprzecznosci_i_nie_robi_falszywych_alarmow() {
    use genea_core::{Gender, Relation};
    let db = Db::open_in_memory().unwrap();
    let t = db.create_tree("T").unwrap();
    let mk = |first: &str, g: Gender, birth: &str, death: &str| {
        let mut p = genea_core::Person::new(first, "K");
        p.gender = g;
        p.birth_date = birth.into();
        p.death_date = death.into();
        p.birth_year = genea_core::extract_year(birth);
        db.insert_person(&p).unwrap();
        db.add_person_to_tree(t.id, p.id, "").unwrap();
        p
    };
    let ojciec = mk("Ojciec", Gender::Male, "1900", "1940");
    let matka = mk("Matka", Gender::Female, "ok. 1905", "");
    let ok_dziecko = mk("Dobre", Gender::Male, "1930", "");
    let starsze = mk("Starsze", Gender::Male, "1890", ""); // older than the father
    let po_smierci = mk("Pozne", Gender::Female, "1945", ""); // the mother is alive, the father died in 1940 (+1 slack → 1941)
    let _umarl_przed = mk("Wczesny", Gender::Male, "1950", "1940"); // death before birth
    let _stary = mk("Stary", Gender::Male, "1800", "1930"); // 130 lat
    for c in [&ok_dziecko, &starsze, &po_smierci] {
        db.link_relative(c.id, ojciec.id, Relation::Father, None).unwrap();
    }
    db.link_relative(ok_dziecko.id, matka.id, Relation::Mother, None).unwrap();
    // a wedding after the husband's death and at a child's age
    db.link_relative(ojciec.id, matka.id, Relation::Wife, None).unwrap();
    let rel = db.family_of(ojciec.id).unwrap().into_iter().find(|m| m.role == "spouse").unwrap().relationship_id;
    db.update_relationship(rel, "1945", "", "").unwrap();
    // "1900" without a date = a default value, not knowledge
    let mut def = genea_core::Person::new("Domyslny", "K");
    def.birth_year = Some(1900);
    db.insert_person(&def).unwrap();
    db.add_person_to_tree(t.id, def.id, "").unwrap();

    let issues = db.consistency_check(t.id).unwrap();
    let has = |code: &str, who: &str| issues.iter().any(|i| i.code == code && i.person_name.contains(who));
    assert!(has("death_before_birth", "Wczesny"));
    assert!(has("age_over_120", "Stary"));
    assert!(has("child_older_than_parent", "Starsze"));
    assert!(has("born_after_parent_death", "Pozne"));
    assert!(has("marriage_after_death", "Ojciec"));
    assert!(has("default_year_1900", "Domyslny"));
    // no false alarms: a good child and "ok. 1905" give no problem
    assert!(!issues.iter().any(|i| i.person_name.contains("Dobre")), "{issues:?}");
    assert!(!issues.iter().any(|i| i.code == "child_older_than_parent" && i.person_name.contains("Dobre")));
    // 1900 without a date does NOT take part in comparisons (no conclusions about age)
    assert!(!issues.iter().any(|i| i.person_name.contains("Domyslny") && i.code != "default_year_1900"));
    // errors before warnings
    let first_warning = issues.iter().position(|i| i.severity == "warning").unwrap_or(issues.len());
    assert!(issues[..first_warning].iter().all(|i| i.severity == "error"));
}
#[test]
fn duplikaty_rozstrzyga_data_urodzenia() {
    let db = Db::open_in_memory().unwrap();
    let t = db.create_tree("T").unwrap();
    let mk = |first: &str, last: &str, maiden: &str, birth: &str, year: Option<i32>| {
        let mut p = genea_core::Person::new(first, last);
        p.maiden_name = maiden.into();
        p.birth_date = birth.into();
        p.birth_year = year;
        db.insert_person(&p).unwrap();
        db.add_person_to_tree(t.id, p.id, "").unwrap();
        p
    };
    // pewne: identyczna data (3 rekordy)
    mk("Adolf", "Sosnowski", "", "20 września 1876", Some(1876));
    mk("Adolf", "Sosnowski", "", "20 września 1876", Some(1876));
    mk("Adolf", "Sosnowski", "", "20 września 1876", Some(1876));
    // medium: the same year, a different notation
    mk("Jan", "Wróblewski", "", "1846", Some(1846));
    mk("Jan", "Wróblewski", "", "ok. 1846", Some(1846));
    // different birth years of the same first name and surname: NOT reported
    mk("Jan", "Wróblewski", "", "1783", Some(1783));
    mk("Jan", "Wróblewski", "", "1905", Some(1905));
    // low: neither has dates; "1900 without a date" counts as none too
    mk("Ewa", "Brak", "", "", None);
    mk("Ewa", "Brak", "", "", Some(1900));
    // two different maiden names → lowered to low with a warning
    mk("Krystyna", "Żurek", "Wąsowicz", "1950", Some(1950));
    mk("Krystyna", "Żurek", "Kowalczyk", "1950", Some(1950));
    // sam w swoim rodzaju
    mk("Samotny", "Jeden", "", "1800", Some(1800));

    let g = db.possible_duplicates(t.id).unwrap();
    let find = |name: &str| g.iter().find(|x| x.people[0].name.contains(name));
    let sosnowski = find("Sosnowski").unwrap();
    assert_eq!((sosnowski.confidence, sosnowski.people.len(), sosnowski.warning), ("high", 3, ""));
    let jan = find("Wróblewski").unwrap();
    assert_eq!((jan.confidence, jan.people.len()), ("medium", 2)); // 1783 and 1905 are not included
    assert!(jan.people.iter().all(|p| p.birth_date == "1846" || p.birth_date == "ok. 1846"));
    assert_eq!(find("Brak").unwrap().confidence, "low");
    let zurek = find("Żurek").unwrap();
    assert_eq!((zurek.confidence, zurek.warning), ("low", "maiden_names_differ"));
    assert!(find("Jeden").is_none());
    // order: high, medium, low
    assert_eq!(g.iter().map(|x| x.confidence).collect::<Vec<_>>(), vec!["high", "medium", "low", "low"]);
}
#[test]
fn klucz_miejscowosci_i_indeks() {
    use genea_db::place_key;
    assert_eq!(place_key("Barwałd Górny, Domus 83"), "barwald gorny");
    assert_eq!(place_key("Barwald Gorny"), "barwald gorny");
    assert_eq!(place_key("Lipnica, dom 43"), "lipnica");
    assert_eq!(place_key("Kraków (par. św. Mikołaja)"), "krakow");
    assert_eq!(place_key("Cerekiew (dom nr 48), pow. brzeski"), "cerekiew");
    assert_eq!(place_key("Podlesie 15"), "podlesie");
    assert_eq!(place_key("  "), "");

    let db = Db::open_in_memory().unwrap();
    let t = db.create_tree("T").unwrap();
    let mk = |first: &str, birth: &str, death: &str| {
        let mut p = genea_core::Person::new(first, "K");
        p.birth_place = birth.into();
        p.death_place = death.into();
        db.insert_person(&p).unwrap();
        db.add_person_to_tree(t.id, p.id, "").unwrap();
        p
    };
    let a = mk("A", "Barwałd Górny, Domus 83", "Kraków");
    let _b = mk("B", "Barwald Gorny", "");
    let _c = mk("C", "Barwałd Górny", "Kraków");
    // a wedding: both people count once toward the locality
    let d = mk("D", "", "");
    db.link_relative(a.id, d.id, genea_core::Relation::Wife, None).unwrap();
    let rel = db.family_of(a.id).unwrap()[0].relationship_id;
    db.update_relationship(rel, "1900", "Kraków", "").unwrap();

    let grouped = db.place_index(true).unwrap();
    let barwald = grouped.iter().find(|r| r.name == "Barwałd Górny").expect("wariant z polskimi znakami jako nazwa");
    assert_eq!((barwald.people, barwald.births), (3, 3));
    let krakow = grouped.iter().find(|r| r.name == "Kraków").unwrap();
    assert_eq!((krakow.people, krakow.deaths, krakow.marriages), (3, 2, 2)); // A, C, D
    let raw = db.place_index(false).unwrap();
    assert!(raw.iter().any(|r| r.name == "Barwald Gorny") && raw.iter().any(|r| r.name == "Barwałd Górny"));
}
#[test]
fn kontrola_plikow_i_folderow() {
    use genea_core::MediaFile;
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    let t = db.create_tree("Drzewo Testowe").unwrap();
    let jan = person(&db, "Jan", "Kowalski");
    let ewa = person(&db, "Ewa", "Nowak");
    db.add_person_to_tree(t.id, jan.id, "Drzewo Testowe/Kowalski/Kowalski_Jan").unwrap();
    db.add_person_to_tree(t.id, ewa.id, "Drzewo Testowe/Nowak/Stary_Folder").unwrap(); // nazwa nieaktualna
    let root = dir.path().join("Drzewo Testowe");
    std::fs::create_dir_all(root.join("Kowalski/Kowalski_Jan/dokumenty")).unwrap();
    std::fs::create_dir_all(root.join("Nowak/Stary_Folder/zdjecia")).unwrap();
    std::fs::write(root.join("Kowalski/Kowalski_Jan/dokumenty/akt.jpg"), b"x").unwrap(); // zarejestrowany
    std::fs::write(root.join("Kowalski/Kowalski_Jan/dokumenty/nowy.jpg"), b"x").unwrap(); // without a record
    std::fs::write(root.join("Nowak/Stary_Folder/zdjecia/obce.jpg"), b"x").unwrap(); // Jan's file lying at Ewa's
    let mk = |p: &genea_core::Person, path: &str| MediaFile {
        id: uuid::Uuid::now_v7(),
        person_id: p.id,
        file_path: path.into(),
        kind: "Document".into(),
        description: String::new(),
        date: String::new(),
        certificate_type: "None".into(),
        sha256: "x".into(),
        size: 1,
    };
    db.add_media_file(&mk(&jan, "Drzewo Testowe/Kowalski/Kowalski_Jan/dokumenty/akt.jpg")).unwrap();
    db.add_media_file(&mk(&jan, "Drzewo Testowe/Nowak/Stary_Folder/zdjecia/obce.jpg")).unwrap(); // outside the person's folder
    db.add_media_file(&mk(&jan, "Drzewo Testowe/Kowalski/Kowalski_Jan/dokumenty/zginal.jpg")).unwrap(); // missing on disk
                                                                                                        // a person with a folder that does not exist
    let anna = person(&db, "Anna", "Brak");
    db.add_person_to_tree(t.id, anna.id, "Drzewo Testowe/Brak/Brak_Anna").unwrap();

    let issues = db.file_check(t.id, dir.path()).unwrap();
    let has = |code: &str, who: &str| issues.iter().any(|i| i.code == code && i.person_name.contains(who));
    assert!(has("file_missing", "Kowalski"));
    assert!(has("file_outside_folder", "Kowalski"));
    assert!(has("folder_missing", "Brak"));
    assert!(has("folder_name_stale", "Nowak"));
    assert!(has("file_unregistered", "Kowalski")); // nowy.jpg
    assert!(!issues.iter().any(|i| i.code == "file_missing" && i.args[0].ends_with("akt.jpg")));
    // errors before information
    assert!(issues.iter().position(|i| i.severity == "info").unwrap() > issues.iter().rposition(|i| i.severity == "error").unwrap());
}
#[test]
fn mapa_pokrycia_przodkow() {
    use genea_core::facts::*;
    use genea_core::{Gender, MediaFile, Relation};
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    let t = db.create_tree("T").unwrap();
    let mk = |first: &str, g: Gender, birth: &str, death: &str| {
        let mut p = genea_core::Person::new(first, "K");
        p.gender = g;
        p.birth_date = birth.into();
        p.death_date = death.into();
        p.birth_year = genea_core::extract_year(birth);
        db.insert_person(&p).unwrap();
        db.add_person_to_tree(t.id, p.id, "").unwrap();
        p
    };
    let ja = mk("Ja", Gender::Male, "1990", "");
    let ojciec = mk("Ojciec", Gender::Male, "1960", "");
    let matka = mk("Matka", Gender::Female, "", "");
    let dziadek = mk("Dziadek", Gender::Male, "1930", "1990");
    db.link_relative(ja.id, ojciec.id, Relation::Father, None).unwrap();
    db.link_relative(ja.id, matka.id, Relation::Mother, None).unwrap();
    db.link_relative(ojciec.id, dziadek.id, Relation::Father, None).unwrap(); // babcia nieznana = luka
                                                                              // the parents' wedding with a source
    db.link_relative(ojciec.id, matka.id, Relation::Wife, None).unwrap();
    let rel = db.family_of(ojciec.id).unwrap().into_iter().find(|m| m.role == "spouse").unwrap().relationship_id;
    let src = SourceRecord {
        id: uuid::Uuid::now_v7(),
        name: "Akt ślubu".into(),
        kind: "Document".into(),
        file_path: String::new(),
        url: String::new(),
        notes: String::new(),
        person_id: None,
        repository: String::new(),
        reference: String::new(),
        accessed_at: String::new(),
    };
    db.save_source(&src).unwrap();
    db.save_marriage(rel, "1985", "", "", Some(src.id), &[]).unwrap();
    // the father's birth record as a file (exists) and the grandfather's (no file on disk -> does not count)
    std::fs::create_dir_all(dir.path().join("a")).unwrap();
    std::fs::write(dir.path().join("a/ojciec.jpg"), b"x").unwrap();
    let cert = |p: &genea_core::Person, path: &str, c: &str| MediaFile {
        id: uuid::Uuid::now_v7(),
        person_id: p.id,
        file_path: path.into(),
        kind: "Document".into(),
        description: String::new(),
        date: String::new(),
        certificate_type: c.into(),
        sha256: "x".into(),
        size: 1,
    };
    db.add_media_file(&cert(&ojciec, "a/ojciec.jpg", "BirthCertificate")).unwrap();
    db.add_media_file(&cert(&dziadek, "a/nie_ma.jpg", "BirthCertificate")).unwrap();
    // the grandfather's baptism with a source
    db.save_event(
        &EventRecord {
            id: uuid::Uuid::now_v7(),
            person_id: dziadek.id,
            kind: "Baptism".into(),
            date: String::new(),
            place: String::new(),
            notes: String::new(),
            source_id: Some(src.id),
        },
        &[],
    )
    .unwrap();

    let rows = db.ancestor_coverage(ja.id, 2, dir.path(), 2026).unwrap();
    let row = |n: u32| rows.iter().find(|r| r.number == n).unwrap();
    assert_eq!((row(1).generation, row(2).generation, row(4).generation), (0, 1, 2));
    assert_eq!((row(2).name.as_str(), row(2).birth), ("K Ojciec", "certificate")); // a record as a file
    assert_eq!(row(3).birth, "none"); // the mother without a date
    assert_eq!((row(4).name.as_str(), row(4).birth, row(4).death), ("K Dziadek", "source", "date")); // the record file does not exist -> a source
    assert!(row(5).person_id.is_none() && row(5).birth == "none"); // luka: babcia
                                                                   // the parents' (2,3) wedding with a source -> both rows; other couples without both parents -> "na"
    assert_eq!((row(2).marriage, row(3).marriage), ("source", "source")); // the date 1985 is there too, but the source is higher
    assert_eq!(row(4).marriage, "na");
    // the death of a living person (born 1990, no death data) = not applicable
    assert_eq!(row(1).death, "na");
    // pokolenia wstecz: 0 (nr 1), 1 (2–3), 2 (4–7)
    assert_eq!(rows.iter().map(|r| r.number).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5, 6, 7]);
}
#[test]
fn modul_badawczy_tropy_pytania_dziennik_lista_komentarze() {
    use genea_core::research::*;
    let db = Db::open_in_memory().unwrap();
    let t = db.create_tree("T").unwrap();
    let jan = person(&db, "Jan", "Kowalski");
    db.add_person_to_tree(t.id, jan.id, "").unwrap();
    // tropy
    let lead = LeadRecord {
        id: uuid::Uuid::now_v7(),
        person_id: jan.id,
        text: "AP Szczecin — kwerenda".into(),
        url: "https://szczecin.ap.gov.pl".into(),
    };
    db.save_lead(&lead).unwrap();
    assert!(db.save_lead(&LeadRecord { text: " ".into(), url: String::new(), ..lead.clone() }).is_err());
    assert_eq!(db.list_leads(jan.id).unwrap(), vec![lead.clone()]);
    assert_eq!(db.list_tree_leads(t.id).unwrap()[0].person_name, "Kowalski Jan");
    db.delete_lead(lead.id).unwrap();
    assert!(db.list_leads(jan.id).unwrap().is_empty());
    // questions: answered requires a finding
    let q = QuestionRecord {
        id: uuid::Uuid::now_v7(),
        person_id: jan.id,
        question: "Gdzie księgi parafii?".into(),
        status: "Open".into(),
        answer: String::new(),
        created_on: "2026-10-24".into(),
        closed_on: String::new(),
    };
    db.save_question(&q).unwrap();
    assert!(db.save_question(&QuestionRecord { status: "Answered".into(), ..q.clone() }).is_err());
    db.save_question(&QuestionRecord { status: "Answered".into(), answer: "LVIA, fond 1685".into(), ..q.clone() }).unwrap();
    // the log, including a negative result; deleting a question detaches the entry, does not delete it
    let log = LogRecord {
        id: uuid::Uuid::now_v7(),
        person_id: jan.id,
        question_id: Some(q.id),
        searched_on: "2026-10-24".into(),
        searched_where: "epaveldas.lt 1900–1910".into(),
        outcome: "NotFound".into(),
        notes: "nie ma".into(),
        source_id: None,
    };
    db.save_log(&log).unwrap();
    assert!(db.save_log(&LogRecord { outcome: "Dziwny".into(), ..log.clone() }).is_err());
    db.delete_question(q.id).unwrap();
    let l = db.list_log(jan.id).unwrap();
    assert_eq!((l.len(), l[0].question_id), (1, None));
    // the review list: feeding does not duplicate and does not restore resolved items
    let mut dead = genea_core::Person::new("Wczesny", "K");
    dead.birth_date = "1950".into();
    dead.death_date = "1940".into();
    dead.birth_year = Some(1950);
    db.insert_person(&dead).unwrap();
    db.add_person_to_tree(t.id, dead.id, "").unwrap();
    assert_eq!(db.seed_review_from_check(t.id).unwrap(), 1);
    assert_eq!(db.seed_review_from_check(t.id).unwrap(), 0);
    let mut item = db.list_review(t.id).unwrap().remove(0).item;
    assert_eq!(
        (item.kind.as_str(), item.description.as_str(), item.origin.as_str()),
        ("check", "death_before_birth|1950|1940", "kontrola")
    );
    item.status = "Done".into();
    db.save_review(&item).unwrap();
    assert!(!db.list_review(t.id).unwrap()[0].item.resolved_on.is_empty());
    assert_eq!(db.seed_review_from_check(t.id).unwrap(), 0); // a resolved item does not come back
                                                             // comments: editing an external comment keeps the old text in the remark
    let c = CommentRecord {
        id: uuid::Uuid::now_v7(),
        person_id: jan.id,
        text: "treść".into(),
        author: "Ewa".into(),
        created_on: String::new(),
        updated_on: String::new(),
        origin: "Publikator".into(),
        external_id: "42".into(),
        external_status: "approved".into(),
        external_version: Some(1),
        remark: String::new(),
    };
    db.save_comment(&c).unwrap();
    db.save_comment(&CommentRecord { text: "nowa treść".into(), ..c.clone() }).unwrap();
    let got = db.list_comments(jan.id).unwrap();
    assert_eq!((got[0].text.as_str(), got[0].external_version), ("nowa treść", Some(1)));
    assert!(got[0].remark.contains("poprzednia treść: treść"));
    // mapowanie dawnych Id
    db.record_legacy_ids("mssql", "persons", &[(10, jan.id)]).unwrap();
    assert_eq!(db.legacy_id_map("mssql", "persons").unwrap().get(&10), Some(&jan.id));
}
#[test]
fn scalanie_osob_przepina_wszystko_uzupelnia_puste_i_ma_dokladny_podglad() {
    use genea_core::facts::*;
    use genea_core::research::*;
    use genea_core::{Gender, MediaFile, Relation};
    let db = Db::open_in_memory().unwrap();
    let t1 = db.create_tree("Jedno").unwrap();
    let t2 = db.create_tree("Drugie").unwrap();
    let mk = |first: &str, g: Gender, birth: &str| {
        let mut p = genea_core::Person::new(first, "Sosnowski");
        p.gender = g;
        p.birth_date = birth.into();
        p.birth_year = genea_core::extract_year(birth);
        db.insert_person(&p).unwrap();
        p
    };
    // the main record (with relationships) and a copy (with data the main one lacks)
    let glowny = mk("Adolf", Gender::Male, "20 września 1876");
    let mut kopia = mk("Adolf", Gender::Male, "20 września 1876");
    kopia.birth_place = "Boroszów".into();
    kopia.notes = "z importu".into();
    kopia.death_date = "1950".into();
    kopia.birth_street = "Długa".into();
    kopia.birth_house_number = "5".into();
    db.update_person(&kopia).unwrap();
    let zona = mk("Anna", Gender::Female, "1880");
    let syn = mk("Syn", Gender::Male, "1905");
    db.add_person_to_tree(t1.id, glowny.id, "Jedno/J/J_Adolf").unwrap();
    db.add_person_to_tree(t1.id, kopia.id, "Jedno/J/J_Adolf_kopia").unwrap(); // the same tree: detaching
    db.add_person_to_tree(t2.id, kopia.id, "Drugie/J/J_Adolf").unwrap(); // another tree: moving
    for p in [&zona, &syn] {
        db.add_person_to_tree(t1.id, p.id, "").unwrap();
    }
    // relationships: the main one has a wife; the copy has THE SAME wife (a duplicate marriage with a source and date) and a son
    db.link_relative(glowny.id, zona.id, Relation::Wife, None).unwrap();
    db.link_relative(kopia.id, zona.id, Relation::Wife, None).unwrap_or(0);
    db.link_relative(kopia.id, syn.id, Relation::Son, None).unwrap();
    let src = SourceRecord {
        id: uuid::Uuid::now_v7(),
        name: "Akt ślubu".into(),
        kind: "Document".into(),
        file_path: String::new(),
        url: String::new(),
        notes: String::new(),
        person_id: None,
        repository: String::new(),
        reference: String::new(),
        accessed_at: String::new(),
    };
    db.save_source(&src).unwrap();
    let m_kopii = db.family_of(kopia.id).unwrap().into_iter().find(|m| m.role == "spouse").map(|m| m.relationship_id);
    if let Some(rel) = m_kopii {
        db.save_marriage(rel, "1903", "Kraków", "", Some(src.id), &[]).unwrap();
    }
    // an event, a file (one with a duplicate by content at the main one), a residence, a lead
    db.save_event(
        &EventRecord {
            id: uuid::Uuid::now_v7(),
            person_id: kopia.id,
            kind: "Baptism".into(),
            date: "1876".into(),
            place: String::new(),
            notes: String::new(),
            source_id: None,
        },
        &[],
    )
    .unwrap();
    let file = |p: &genea_core::Person, path: &str, sha: &str| MediaFile {
        id: uuid::Uuid::now_v7(),
        person_id: p.id,
        file_path: path.into(),
        kind: "Document".into(),
        description: String::new(),
        date: String::new(),
        certificate_type: "None".into(),
        sha256: sha.into(),
        size: 1,
    };
    db.add_media_file(&file(&glowny, "Jedno/J/J_Adolf/dokumenty/a.jpg", "AAA")).unwrap();
    db.add_media_file(&file(&kopia, "Jedno/J/J_Adolf_kopia/dokumenty/a_kopia.jpg", "AAA")).unwrap(); // the same content
    db.add_media_file(&file(&kopia, "Jedno/J/J_Adolf_kopia/dokumenty/b.jpg", "BBB")).unwrap();
    let mut res = genea_core::Residence::default();
    res.id = uuid::Uuid::now_v7();
    res.person_id = kopia.id;
    res.city = "Kraków".into();
    db.save_residence(&res).unwrap();
    db.save_lead(&LeadRecord { id: uuid::Uuid::now_v7(), person_id: kopia.id, text: "trop".into(), url: String::new() }).unwrap();

    let przed = db.family_of(glowny.id).unwrap().len();
    // PREVIEW: the same counts as the execution, but the database untouched afterwards
    let podglad = db.merge_persons(glowny.id, kopia.id, true).unwrap();
    assert!(db.get_person(kopia.id).unwrap().is_some(), "podgląd nie może usuwać");
    assert_eq!(db.family_of(glowny.id).unwrap().len(), przed);
    assert_eq!(db.list_person_media(kopia.id).unwrap().len(), 2);
    // WYKONANIE
    let rep = db.merge_persons(glowny.id, kopia.id, false).unwrap();
    assert_eq!(rep, podglad, "podgląd i wykonanie dają ten sam raport");
    assert!(db.get_person(kopia.id).unwrap().is_none());
    assert!(
        rep.filled_fields.contains(&"birth_place".to_string())
            && rep.filled_fields.contains(&"death_date".to_string())
            && rep.filled_fields.contains(&"birth_address".to_string())
    );
    assert!(rep.notes_appended);
    let g = db.get_person(glowny.id).unwrap().unwrap();
    assert_eq!((g.birth_place.as_str(), g.death_date.as_str(), g.birth_street.as_str()), ("Boroszów", "1950", "Długa"));
    assert!(g.notes.contains("[scalono z rekordu") && g.notes.contains("z importu"));
    assert_eq!(g.birth_date, "20 września 1876"); // an existing one is not overwritten
                                                  // trees: moved to "Drugie", detached in "Jedno"
    assert_eq!((rep.trees_moved, rep.trees_dropped), (1, 1));
    assert_eq!(db.person_trees(glowny.id).unwrap().len(), 2);
    // relationships: the wife once (the duplicate marriage merged and filled with a date/source), the son repointed
    let fam = db.family_of(glowny.id).unwrap();
    assert_eq!(fam.iter().filter(|m| m.role == "spouse").count(), 1);
    assert_eq!(fam.iter().filter(|m| m.role == "child").count(), 1);
    let facts = db.person_facts(glowny.id).unwrap();
    let ml = facts.facts.iter().find(|f| f.owner == "marriage").unwrap();
    assert_eq!((ml.date.as_str(), ml.source_name.as_str()), ("1903", "Akt ślubu"));
    // other tables moved; a duplicate file by content rejected
    assert_eq!(db.list_person_media(glowny.id).unwrap().len(), 2); // a.jpg + b.jpg (a_kopia.jpg = duplikat)
    assert_eq!(rep.media_duplicates_dropped, 1);
    assert_eq!(db.list_residences(glowny.id).unwrap().len(), 1);
    assert_eq!(db.list_leads(glowny.id).unwrap().len(), 1);
    assert_eq!(db.list_events(glowny.id).unwrap().len(), 1);
    // cannot merge with itself or with a deleted one
    assert!(db.merge_persons(glowny.id, glowny.id, true).is_err());
    assert!(db.merge_persons(glowny.id, kopia.id, true).is_err());
}

#[test]
fn baza_z_nowszym_schematem_otwiera_sie_tylko_za_zgoda_i_bez_migracji() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("genea.sqlite");
    drop(Db::open(&path).unwrap());
    {
        // a "newer program version" bumped the schema and added a table
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(&format!("CREATE TABLE nowa_rzecz (x TEXT); PRAGMA user_version = {};", SCHEMA_VERSION + 1)).unwrap();
    }
    assert!(matches!(Db::open(&path), Err(genea_db::DbError::NewerSchema(f, k)) if f == SCHEMA_VERSION + 1 && k == SCHEMA_VERSION));
    let db = Db::open_with(&path, true).unwrap();
    assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION + 1, "migracje nie mogą cofać ani ruszać nowszego schematu");
    assert!(db.list_trees().unwrap().is_empty());
}

#[test]
fn zapamietana_wersja_programu() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.record_app_version("2.0.2", false).unwrap(), None);
    assert_eq!(db.get_meta("max_app_version").unwrap().as_deref(), Some("2.0.2"));
    assert_eq!(db.record_app_version("2.0.10", false).unwrap(), None);
    // an older version: a warning, the write unchanged
    assert_eq!(db.record_app_version("2.0.9", false).unwrap().as_deref(), Some("2.0.10"));
    assert_eq!(db.get_meta("max_app_version").unwrap().as_deref(), Some("2.0.10"));
    // after a deliberate rollback to the previous version — lowered without a warning
    assert_eq!(db.record_app_version("2.0.9", true).unwrap(), None);
    assert_eq!(db.get_meta("max_app_version").unwrap().as_deref(), Some("2.0.9"));
}

/// Deleting a person from the last tree (and a whole tree) cleans up ALL their records, while shared things stay:
/// a source used by another person's fact passes to them, and participation in someone else's fact stays as a first and last name.
#[test]
fn usuniecie_osoby_sprzata_wszystko_i_zachowuje_rzeczy_wspolne() {
    use genea_core::facts::{EventRecord, ParticipantRecord, SourceRecord};
    use genea_core::research::{CommentRecord, LeadRecord};
    let mut db = Db::open_in_memory().unwrap();
    let tree = db.create_tree("Rodzina").unwrap();
    let a = person(&db, "Jan", "Nowak");
    let b = person(&db, "Anna", "Nowak");
    db.add_person_to_tree(tree.id, a.id, "").unwrap();
    db.add_person_to_tree(tree.id, b.id, "").unwrap();
    let src: SourceRecord =
        serde_json::from_value(serde_json::json!({ "id": uuid::Uuid::now_v7(), "name": "Akt chrztu 1890/12", "person_id": a.id })).unwrap();
    db.save_source(&src).unwrap();
    let own: SourceRecord =
        serde_json::from_value(serde_json::json!({ "id": uuid::Uuid::now_v7(), "name": "Notatka Jana", "person_id": a.id })).unwrap();
    db.save_source(&own).unwrap();
    // Anna's baptism: Jan's source, Jan as a godfather
    let ev = EventRecord {
        id: uuid::Uuid::now_v7(),
        person_id: b.id,
        kind: "Baptism".into(),
        date: "1890".into(),
        place: String::new(),
        notes: String::new(),
        source_id: Some(src.id),
    };
    db.save_event(
        &ev,
        &[ParticipantRecord { id: None, role: "Godparent".into(), person_id: Some(a.id), name: String::new(), notes: String::new() }],
    )
    .unwrap();
    db.save_lead(&LeadRecord { id: uuid::Uuid::now_v7(), person_id: a.id, text: "sprawdzić".into(), url: String::new() }).unwrap();
    let c: CommentRecord =
        serde_json::from_value(serde_json::json!({ "id": uuid::Uuid::now_v7(), "person_id": a.id, "text": "uwaga" })).unwrap();
    db.save_comment(&c).unwrap();
    db.add_face_embedding(&a.id.to_string(), "m", &[0.1, 0.2], 0.9, "f.jpg", "1,1,2,2", "test", false).unwrap();

    assert!(db.remove_person_from_tree(tree.id, a.id).unwrap(), "osoba z jedynego drzewa jest usuwana");
    fn alive(db: &Db, table: &str) -> Vec<genea_db::RawRow> {
        db.raw_rows(table).unwrap().into_iter().filter(|r| r.deleted_at.is_none()).collect()
    }
    fn by_id(db: &Db, table: &str, id: uuid::Uuid) -> genea_db::RawRow {
        db.raw_rows(table).unwrap().into_iter().find(|r| r.id == id.to_string()).unwrap()
    }
    assert!(
        alive(&db, "research_leads").is_empty() && alive(&db, "person_comments").is_empty() && alive(&db, "face_embeddings").is_empty()
    );
    // the source used by Anna's baptism → passes to Anna; Jan's own note → deleted
    let s = by_id(&db, "sources", src.id);
    assert!(s.deleted_at.is_none());
    assert_eq!(s.fields["person_id"].as_deref(), Some(b.id.to_string().as_str()));
    assert!(by_id(&db, "sources", own.id).deleted_at.is_some());
    // the godfather stays as a first and last name
    let p = alive(&db, "event_participants");
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].fields["person_id"].clone(), p[0].fields["name"].as_deref()), (None, Some("Jan Nowak")));

    // the whole tree: Anna and her baptism with the participant vanish too
    db.delete_tree(tree.id).unwrap();
    assert!(alive(&db, "events").is_empty() && alive(&db, "event_participants").is_empty() && alive(&db, "sources").is_empty());
}

#[test]
fn drzewo_z_wybranym_folderem() {
    let db = Db::open_in_memory().unwrap();
    let a = db.create_tree_in("Wróblewscy", Some("Rodzina_Wróblewskich")).unwrap();
    assert_eq!(a.folder, "Rodzina_Wróblewskich");
    // the same folder for a second tree — refused (regardless of letter case)
    assert!(db.create_tree_in("Inne", Some("rodzina_wróblewskich")).unwrap_err().to_string().contains("Wróblewscy"));
    for bad in ["a/b", "..", "C:", "kopie", "_Badania", " "] {
        let r = db.create_tree_in(&format!("X{bad}"), Some(bad));
        assert!(bad.trim().is_empty() || r.is_err(), "{bad}");
    }
    // without a folder — the name from the tree name (as before)
    assert_eq!(db.create_tree("Zalesie").unwrap().folder, "Zalesie");
}
