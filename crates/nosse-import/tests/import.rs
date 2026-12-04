// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
// The tests build data step by step (Default + assignments) - clearer than a long struct-update literal.
#![allow(clippy::field_reassign_with_default)]

use std::fs;

use nosse_core::Gender;
use nosse_db::Db;
use nosse_import::{commit, decode_text, parse_gedcom, read_xlsx, write_template, ImportSource};

fn mini() -> ImportSource {
    let bytes = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mini.ged")).unwrap();
    let (text, enc) = decode_text(&bytes);
    assert_eq!(enc, "UTF-8");
    parse_gedcom(&text)
}

#[test]
fn plik_wzorcowy_odczyt() {
    let src = mini();
    // I5 without a name skipped with a warning
    assert_eq!(src.persons.len(), 5);
    assert_eq!(src.families.len(), 2);
    assert!(src.warnings.iter().any(|w| w.contains("I5")));

    let jozef = &src.persons[0];
    assert_eq!((jozef.first_name.as_str(), jozef.last_name.as_str()), ("Józef Antoni", "Wróblewski"));
    assert_eq!(jozef.birth_date, "22 lutego 1947");
    assert_eq!(
        (jozef.birth_place.as_str(), jozef.birth_voivodeship.as_str(), jozef.birth_country.as_str()),
        ("Wieliczka", "małopolskie", "Polska")
    );
    assert_eq!(jozef.death_date, "ok. 2010");
    assert_eq!(jozef.cemetery, "Cmentarz Rakowicki, Kraków");
    assert_eq!(jozef.occupation, "górnik");
    // the first residence = birth, the second = RESI with a street
    assert_eq!(jozef.residences.len(), 2);
    assert_eq!((jozef.residences[0].reason.as_str(), jozef.residences[0].city.as_str()), ("Birth", "Wieliczka"));
    assert_eq!(
        (jozef.residences[1].street.as_str(), jozef.residences[1].city.as_str(), jozef.residences[1].date.as_str()),
        ("ul. Długa 12", "Kraków", "1975")
    );

    // a woman with an unambiguous _MARNM: the married name, the maiden name from NAME; a Polish dotted date
    let anna = &src.persons[1];
    assert_eq!((anna.last_name.as_str(), anna.maiden_name.as_str()), ("Wróblewski", "Śliwa"));
    assert_eq!(anna.birth_date, "11 listopada 1950");
    assert!(anna.notes.is_empty());

    // a doubtful _MARNM ("Nowak/Kot"): the surname unchanged, information in the notes, a multi-line note
    let maria = &src.persons[3];
    assert_eq!((maria.last_name.as_str(), maria.maiden_name.as_str()), ("Kos", ""));
    assert_eq!(maria.notes[0], "Nazwisko po mężu: Nowak/Kot");
    assert_eq!(maria.notes[1], "Wątpliwy wariant nazwiska.\nSprawdzić w księgach.");
    assert_eq!(maria.birth_date, "między 1734 a 1793");

    let fam = &src.families[0];
    assert_eq!((fam.husband.as_deref(), fam.wife.as_deref(), fam.children.len()), (Some("I1"), Some("I2"), 1));
    assert_eq!((fam.marriage_date.as_str(), fam.marriage_place.as_str()), ("12 maja 1970", "Kraków, małopolskie, Polska"));
}

#[test]
fn zapis_do_drzewa_z_relacjami() {
    let src = mini();
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    let tree = db.create_tree("Wróblewscy").unwrap();
    let all: Vec<usize> = (0..src.persons.len()).collect();
    let r = db.with_transaction(|db| Ok(commit(db, tmp.path(), &tree, &src, &all).unwrap())).unwrap();
    assert_eq!((r.added, r.skipped_existing), (5, 0));
    assert_eq!(r.spouse_links, 2);
    // Piotr (I3) appears as a child in TWO families, i.e. has four parents in the data:
    // the two-parent limit accepts the first pair, and the next two links are rejected with a warning
    assert_eq!(r.child_links, 2);
    assert_eq!(r.warnings.iter().filter(|w| w.contains("rodzic–dziecko")).count(), 2);
    let persons = db.list_persons(tree.id).unwrap();
    assert_eq!(persons.len(), 5);
    let anna = persons.iter().find(|p| p.first_name == "Anna").unwrap();
    assert_eq!(anna.gender, Gender::Female);
    assert_eq!(anna.last_name, "Wróblewski");
    // folders on disk
    assert!(tmp.path().join("Wróblewscy/Wróblewski/Wróblewski_Józef_1947/dokumenty").is_dir());
    // miejsca zamieszkania zapisane
    let jozef = persons.iter().find(|p| p.first_name == "Józef Antoni").unwrap();
    assert_eq!(db.list_residences(jozef.id).unwrap().len(), 2);
}

#[test]
fn ponowny_import_pomija_istniejace_i_nie_dubluje_relacji() {
    let src = mini();
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    let tree = db.create_tree("T").unwrap();
    let all: Vec<usize> = (0..src.persons.len()).collect();
    commit(&db, tmp.path(), &tree, &src, &all).unwrap();
    let r2 = commit(&db, tmp.path(), &tree, &src, &all).unwrap();
    assert_eq!((r2.added, r2.skipped_existing, r2.spouse_links), (0, 5, 0));
    assert_eq!(db.list_persons(tree.id).unwrap().len(), 5);
    // another tree: people are created anew (dedup only within a tree)
    let t2 = db.create_tree("T2").unwrap();
    assert_eq!(commit(&db, tmp.path(), &t2, &src, &all).unwrap().added, 5);
}

#[test]
fn relacje_tylko_miedzy_wybranymi() {
    let src = mini();
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    let tree = db.create_tree("T").unwrap();
    // only Józef (0) and Piotr (2): without Anna there is no marriage, there is 1 parent–child link
    let r = commit(&db, tmp.path(), &tree, &src, &[0, 2]).unwrap();
    assert_eq!((r.added, r.spouse_links, r.child_links), (2, 0, 1));
    assert!(commit(&db, tmp.path(), &tree, &src, &[99]).is_err());
}

#[test]
fn transakcja_cofa_przy_bledzie() {
    let src = mini();
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    let tree = db.create_tree("T").unwrap();
    let res: Result<(), nosse_db::DbError> = db.with_transaction(|db| {
        commit(db, tmp.path(), &tree, &src, &[0, 1, 2]).unwrap();
        Err(nosse_db::DbError::Invalid("przerwane".into()))
    });
    assert!(res.is_err());
    assert!(db.list_persons(tree.id).unwrap().is_empty());
}

/// The scale of a real family file: 645 people and 199 families, all four date formats.
#[test]
fn skala_645_osob_199_rodzin() {
    let mut t = String::from("\u{feff}0 HEAD\r\n1 GEDC\r\n2 VERS 5.5.1\r\n1 CHAR UTF-8\r\n");
    let dates = ["22 FEB 1968", "ABT 1918", "1809", "11.11.1966r.", "BET 1734 AND 1793", "BEF 1844"];
    for i in 1..=645 {
        let female = i % 2 == 0;
        t += &format!("0 @I{i}@ INDI\r\n1 NAME Imię{i} /Nazwisko{}/\r\n", i % 40);
        if female {
            t += &format!("2 _MARNM Mężowskie{}\r\n", i % 40);
        }
        t += &format!(
            "1 SEX {}\r\n1 BIRT\r\n2 DATE {}\r\n2 PLAC Miasto{}, małopolskie, Polska\r\n",
            if female { "F" } else { "M" },
            dates[i % dates.len()],
            i % 30
        );
    }
    for f in 1..=199 {
        let (h, w) = (f * 2 - 1, f * 2);
        t += &format!("0 @F{f}@ FAM\r\n1 HUSB @I{h}@\r\n1 WIFE @I{w}@\r\n");
        if f * 2 < 645 {
            t += &format!("1 CHIL @I{}@\r\n", f * 2 + 1);
        }
        t += "1 MARR\r\n2 DATE 1 JAN 1900\r\n";
    }
    t += "0 TRLR\r\n";
    let src = parse_gedcom(&t);
    assert_eq!((src.persons.len(), src.families.len()), (645, 199));
    assert!(src.persons.iter().all(|p| !p.birth_date.is_empty()));
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().unwrap();
    let tree = db.create_tree("Duże").unwrap();
    let all: Vec<usize> = (0..645).collect();
    let r = db.with_transaction(|db| Ok(commit(db, tmp.path(), &tree, &src, &all).unwrap())).unwrap();
    assert_eq!(r.added, 645);
    assert_eq!(r.spouse_links, 199);
    assert_eq!(db.list_persons(tree.id).unwrap().len(), 645);
}

#[test]
fn excel_szablon_i_odczyt() {
    let tmp = tempfile::tempdir().unwrap();
    // an empty template loads with no people and no error
    let tpl = tmp.path().join("szablon.xlsx");
    write_template(&tpl).unwrap();
    let empty = read_xlsx(&tpl).unwrap();
    assert!(empty.persons.is_empty());

    // a sheet with data: text, a number (year), an Excel date, headers in a different order
    let path = tmp.path().join("osoby.xlsx");
    {
        use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};
        let mut wb = Workbook::new();
        let ws = wb.add_worksheet();
        ws.set_name("Osoby").unwrap();
        for (c, h) in ["Imię", "Nazwisko", "Płeć", "Data urodzenia", "Miejsce urodzenia", "Zawód", "Notatki"].iter().enumerate() {
            ws.write(0, c as u16, *h).unwrap();
        }
        ws.write(1, 0, "Jan").unwrap();
        ws.write(1, 1, "Kowalski").unwrap();
        ws.write(1, 2, "M").unwrap();
        ws.write(1, 3, 1918).unwrap(); // sam rok jako liczba
        ws.write(1, 4, "Wieliczka").unwrap();
        ws.write(1, 5, "stolarz").unwrap();
        ws.write(2, 0, "Ewa").unwrap();
        ws.write(2, 1, "Nowak").unwrap();
        ws.write(2, 2, "kobieta").unwrap();
        let d = ExcelDateTime::from_ymd(1968, 2, 22).unwrap();
        ws.write_with_format(2, 3, &d, &Format::new().set_num_format("yyyy-mm-dd")).unwrap();
        ws.write(2, 6, "notatka").unwrap();
        ws.write(3, 5, "tylko zawód").unwrap(); // without a first and last name
        wb.save(&path).unwrap();
    }
    let src = read_xlsx(&path).unwrap();
    assert_eq!(src.persons.len(), 2);
    assert_eq!(src.warnings.len(), 1);
    let jan = &src.persons[0];
    assert_eq!(
        (jan.last_name.as_str(), jan.birth_date.as_str(), jan.gender, jan.occupation.as_str()),
        ("Kowalski", "1918", Some(true), "stolarz")
    );
    assert_eq!(jan.residences[0].reason, "Birth");
    let ewa = &src.persons[1];
    assert_eq!((ewa.birth_date.as_str(), ewa.gender), ("22 lutego 1968", Some(false)));
    assert_eq!(ewa.notes, vec!["notatka".to_string()]);

    // no recognizable columns: a readable error
    let bad = tmp.path().join("zly.xlsx");
    {
        let mut wb = rust_xlsxwriter::Workbook::new();
        wb.add_worksheet().write(0, 0, "Coś").unwrap();
        wb.save(&bad).unwrap();
    }
    assert!(read_xlsx(&bad).is_err());
}

#[test]
fn eksport_gedcom_i_ponowny_import_zgadzaja_sie() {
    use nosse_core::{Gender, Person, Relation};
    use nosse_db::Db;
    let db = Db::open_in_memory().unwrap();
    let t = db.create_tree("Rodzina Testowa").unwrap();
    let mut jan = Person::new("Jan Maria", "Kowalski");
    jan.gender = Gender::Male;
    jan.birth_date = "22 lutego 1900".into();
    jan.birth_place = "Lipnica".into();
    jan.birth_voivodeship = "małopolskie".into();
    jan.birth_country = "Polska".into();
    jan.death_date = "ok. 1960".into();
    jan.death_cemetery = "Rakowicki".into();
    jan.notes = "linia 1\nlinia 2".into();
    let mut ewa = Person::new("Ewa", "Kowalska");
    ewa.gender = Gender::Female;
    ewa.maiden_name = "Nowak".into();
    let mut dziecko = Person::new("Adam", "Kowalski");
    dziecko.gender = Gender::Male;
    dziecko.birth_date = "1925".into();
    for p in [&jan, &ewa, &dziecko] {
        db.insert_person(p).unwrap();
        db.add_person_to_tree(t.id, p.id, "").unwrap();
    }
    db.link_relative(jan.id, ewa.id, Relation::Wife, None).unwrap();
    let rel = db.family_of(jan.id).unwrap()[0].relationship_id;
    db.update_relationship(rel, "1920", "Kraków", "").unwrap();
    db.link_relative(jan.id, dziecko.id, Relation::Son, Some(ewa.id)).unwrap();
    let mut res = nosse_core::Residence::default();
    res.id = uuid::Uuid::now_v7();
    res.person_id = jan.id;
    res.street = "Długa".into();
    res.house_number = "12".into();
    res.city = "Kraków".into();
    res.date_from = "1930".into();
    db.save_residence(&res).unwrap();

    let text = nosse_import::export_gedcom(&db, &t).unwrap();
    assert!(text.starts_with('\u{feff}') && text.contains("\r\n0 TRLR"));
    let src = nosse_import::parse_gedcom(&text);
    assert!(src.warnings.is_empty(), "{:?}", src.warnings);
    assert_eq!(src.persons.len(), 3);
    let by = |first: &str| src.persons.iter().find(|p| p.first_name == first).unwrap();
    let j = by("Jan Maria");
    assert_eq!(
        (j.last_name.as_str(), j.birth_date.as_str(), j.birth_place.as_str(), j.cemetery.as_str()),
        ("Kowalski", "22 lutego 1900", "Lipnica", "Rakowicki")
    );
    assert_eq!(j.notes.join("\n"), "linia 1\nlinia 2");
    // the import adds the birth place as the first residence; the second is our RESI with a street and city
    assert_eq!(j.residences.len(), 2);
    assert!(j.residences.iter().any(|r| r.street == "Długa 12" && r.city == "Kraków"), "{:?}", j.residences);
    // a woman with a maiden name comes back in the same form (married name + maiden)
    let e = by("Ewa");
    assert_eq!((e.last_name.as_str(), e.maiden_name.as_str()), ("Kowalska", "Nowak"));
    // a family: one FAM with husband, wife, child and wedding
    assert_eq!(src.families.len(), 1);
    let f = &src.families[0];
    assert!(f.husband.is_some() && f.wife.is_some());
    assert_eq!((f.children.len(), f.marriage_date.as_str(), f.marriage_place.as_str()), (1, "1920", "Kraków"));
}
