// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use nosse_core::Person;
use nosse_db::{Db, RawRow};
use nosse_import::{inspection_apply, inspection_create};
use rust_xlsxwriter::Workbook;
use uuid::Uuid;

fn live(db: &Db, t: &str) -> Vec<RawRow> {
    db.raw_rows(t).unwrap().into_iter().filter(|r| r.deleted_at.is_none()).collect()
}

#[test]
fn arkusz_pokazuje_braki_a_poprawki_trafiaja_do_bazy() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("g.sqlite")).unwrap();
    let tree = db.create_tree("Drzewo").unwrap();
    let mut jan = Person::new("Jan", "Nowak");
    jan.birth_date = "1900".into();
    let anna = Person::new("Anna", "Nowak");
    let bez = Person::new("Ewa", "Obca"); // without a marriage and an address
    for p in [&jan, &anna, &bez] {
        db.insert_person(p).unwrap();
        db.add_person_to_tree(tree.id, p.id, "").unwrap();
    }
    let rel = |a: Uuid, b: Uuid| {
        let fields = [
            ("person1_id", a.to_string()),
            ("person2_id", b.to_string()),
            ("kind", "Spouse".into()),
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
    };
    rel(jan.id, anna.id);

    let path = tmp.path().join("Inspekcja_drzewa.xlsx");
    let rep = inspection_create(&db, tree.id, &path).unwrap();
    assert_eq!(rep.persons, 3);
    // gaps: Jan (wedding, death, address)=3, Anna (birth, wedding, death, address)=4, Ewa (birth, wedding, death, address)=4
    assert_eq!(rep.missing, 11);

    // the "user" fills in the sheet (the same column layout)
    let corrected = tmp.path().join("poprawiony.xlsx");
    {
        let mut wb = Workbook::new();
        let ws = wb.add_worksheet();
        ws.set_name("Inspekcja").unwrap();
        ws.write(0, 0, "ID").unwrap();
        let rows = [
            (jan.id, "Jan", "Nowak", "1900 zmiana?", "22 lutego 1925", "", "Kraków"), // data ur. inna → zmiana
            (anna.id, "Anna", "Nowak", "3 maja 1905", "", "1 marca 1980", ""),
            (bez.id, "Ewa", "Obca", "", "1 maja 1930", "", "Wieliczka"), // a wedding without a marriage → skipped; an address → new
        ];
        for (n, (id, f, l, ur, slub, zg, adr)) in rows.iter().enumerate() {
            let r = n as u32 + 1;
            ws.write(r, 0, id.to_string()).unwrap();
            ws.write(r, 1, *f).unwrap();
            ws.write(r, 2, *l).unwrap();
            ws.write(r, 5, *ur).unwrap();
            ws.write(r, 6, *slub).unwrap();
            ws.write(r, 7, *zg).unwrap();
            ws.write(r, 8, *adr).unwrap();
        }
        ws.write(4, 0, Uuid::now_v7().to_string()).unwrap(); // obce ID
        wb.save(&corrected).unwrap();
    }
    let a = inspection_apply(&db, tree.id, &corrected).unwrap();
    assert_eq!((a.rows_read, a.unknown_rows, a.persons_changed), (4, 1, 2));
    assert_eq!((a.marriages_changed, a.marriage_skipped), (1, 1));
    assert_eq!((a.residences_created, a.residences_changed), (2, 0));

    let persons = live(&db, "persons");
    let get = |id: Uuid| persons.iter().find(|p| p.id == id.to_string()).unwrap().clone();
    assert_eq!(get(jan.id).fields["birth_date"].as_deref(), Some("1900 zmiana?"));
    assert_eq!(get(jan.id).fields["birth_year"].as_deref(), Some("1900"));
    assert_eq!(get(anna.id).fields["birth_date"].as_deref(), Some("3 maja 1905"));
    assert_eq!(get(anna.id).fields["death_date"].as_deref(), Some("1 marca 1980"));
    assert_eq!(get(bez.id).fields["birth_date"].as_deref().unwrap_or(""), ""); // an empty cell deletes nothing and sets nothing
    assert_eq!(live(&db, "relationships")[0].fields["date"].as_deref(), Some("22 lutego 1925"));
    let res = live(&db, "residences");
    assert!(res.iter().any(|r| r.fields["city"].as_deref() == Some("Kraków")));
    assert!(res.iter().any(|r| r.fields["city"].as_deref() == Some("Wieliczka")));

    // reading the same file again changes nothing
    let again = inspection_apply(&db, tree.id, &corrected).unwrap();
    assert_eq!((again.persons_changed, again.marriages_changed, again.residences_created), (0, 0, 0));
    // after reading, the sheet is rebuilt: fewer gaps
    assert!(a.sheet.missing < rep.missing);
}
