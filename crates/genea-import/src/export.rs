// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Exports a tree to GEDCOM 5.5.1 (UTF-8 with BOM, CRLF). Recreates FAM records from marriage pairs and parent–child relationships.
//! Scope: the tree's people + links whose BOTH ends are in the tree. Dates are written as our text (may be incomplete)
//! without conversion to the GEDCOM format — a deliberate simplification. Names of women with a maiden name:
//! `NAME First /Maiden/` + `2 _MARNM Surname`, i.e. exactly what our import recognizes (an unambiguous swap).

use std::collections::{BTreeMap, HashMap};

use genea_core::{Gender, Person, Tree};
use genea_db::{Db, DbError};
use uuid::Uuid;

/// Splits a value into GEDCOM lines: newlines -> CONT, very long ones -> CONC (without breaking a UTF-8 character).
fn push_value(out: &mut Vec<String>, level: u8, tag: &str, value: &str) {
    let mut lines = value.split(['\n', '\r']).filter(|_| true);
    let first = lines.next().unwrap_or("");
    let chunks = |s: &str| -> Vec<String> {
        let chars: Vec<char> = s.chars().collect();
        if chars.is_empty() {
            return vec![String::new()];
        }
        chars.chunks(200).map(|c| c.iter().collect()).collect()
    };
    let mut head = chunks(first).into_iter();
    out.push(format!("{level} {tag} {}", head.next().unwrap_or_default()).trim_end().to_string());
    for c in head {
        out.push(format!("{} CONC {c}", level + 1));
    }
    for rest in lines {
        let mut parts = chunks(rest).into_iter();
        out.push(format!("{} CONT {}", level + 1, parts.next().unwrap_or_default()).trim_end().to_string());
        for c in parts {
            out.push(format!("{} CONC {c}", level + 1));
        }
    }
}

fn place(parts: &[&str]) -> String {
    parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
}

pub fn export_gedcom(db: &Db, tree: &Tree) -> Result<String, DbError> {
    let persons = db.list_persons(tree.id)?;
    let rels = db.tree_relationships(tree.id)?;
    let by_id: HashMap<Uuid, &Person> = persons.iter().map(|p| (p.id, p)).collect();
    let ptr: HashMap<Uuid, String> = persons.iter().enumerate().map(|(i, p)| (p.id, format!("@I{}@", i + 1))).collect();

    // Families: key (husband, wife); children are added by parents (the parent's gender decides husband/wife).
    #[derive(Default)]
    struct Fam {
        husband: Option<Uuid>,
        wife: Option<Uuid>,
        children: Vec<Uuid>,
        date: String,
        place: String,
    }
    let mut fams: Vec<Fam> = Vec::new();
    let mut index: HashMap<(Option<Uuid>, Option<Uuid>), usize> = HashMap::new();
    for r in rels.iter().filter(|r| r.kind == "Spouse") {
        if index.contains_key(&(Some(r.person1), Some(r.person2))) {
            continue;
        }
        index.insert((Some(r.person1), Some(r.person2)), fams.len());
        fams.push(Fam {
            husband: Some(r.person1),
            wife: Some(r.person2),
            date: r.date.clone(),
            place: r.place.clone(),
            ..Default::default()
        });
    }
    let mut parents_of: BTreeMap<Uuid, (Option<Uuid>, Option<Uuid>)> = BTreeMap::new();
    for r in rels.iter().filter(|r| r.kind == "ParentChild") {
        let Some(parent) = by_id.get(&r.person1) else { continue };
        let e = parents_of.entry(r.person2).or_default();
        match parent.gender {
            Gender::Female if e.1.is_none() => e.1 = Some(parent.id),
            Gender::Female => {}
            _ if e.0.is_none() => e.0 = Some(parent.id),
            _ => {}
        }
    }
    for (child, (father, mother)) in &parents_of {
        let idx = *index.entry((*father, *mother)).or_insert_with(|| {
            fams.push(Fam { husband: *father, wife: *mother, ..Default::default() });
            fams.len() - 1
        });
        fams[idx].children.push(*child);
    }
    let fam_ptr = |i: usize| format!("@F{}@", i + 1);
    let mut fams_of: HashMap<Uuid, Vec<usize>> = HashMap::new();
    let mut famc_of: HashMap<Uuid, usize> = HashMap::new();
    for (i, f) in fams.iter().enumerate() {
        for s in [f.husband, f.wife].into_iter().flatten() {
            fams_of.entry(s).or_default().push(i);
        }
        for c in &f.children {
            famc_of.entry(*c).or_insert(i);
        }
    }

    let mut out: Vec<String> = vec![
        "0 HEAD".into(),
        "1 SOUR Genea".into(),
        format!("2 VERS {}", env!("CARGO_PKG_VERSION")),
        "1 GEDC".into(),
        "2 VERS 5.5.1".into(),
        "2 FORM LINEAGE-LINKED".into(),
        "1 CHAR UTF-8".into(),
        format!("1 NOTE Drzewo: {}", tree.name),
    ];
    for p in &persons {
        out.push(format!("0 {} INDI", ptr[&p.id]));
        let given = p.first_name.trim();
        let (name_surname, married) = if p.gender == Gender::Female
            && !p.maiden_name.trim().is_empty()
            && !p.last_name.trim().is_empty()
            && p.maiden_name.trim() != p.last_name.trim()
        {
            (p.maiden_name.trim().to_string(), Some(p.last_name.trim().to_string()))
        } else {
            (p.last_name.trim().to_string(), None)
        };
        out.push(format!("1 NAME {given} /{name_surname}/"));
        if !given.is_empty() {
            out.push(format!("2 GIVN {given}"));
        }
        if !name_surname.is_empty() {
            out.push(format!("2 SURN {name_surname}"));
        }
        if let Some(m) = married {
            out.push(format!("2 _MARNM {m}"));
        }
        match p.gender {
            Gender::Male => out.push("1 SEX M".into()),
            Gender::Female => out.push("1 SEX F".into()),
            Gender::Unknown => {}
        }
        let (bp, dp) = (
            place(&[&p.birth_place, &p.birth_voivodeship, &p.birth_country]),
            place(&[&p.death_place, &p.death_voivodeship, &p.death_country]),
        );
        if !p.birth_date.trim().is_empty() || !bp.is_empty() {
            out.push("1 BIRT".into());
            if !p.birth_date.trim().is_empty() {
                push_value(&mut out, 2, "DATE", p.birth_date.trim());
            }
            if !bp.is_empty() {
                push_value(&mut out, 2, "PLAC", &bp);
            }
        }
        if !p.death_date.trim().is_empty() || !dp.is_empty() {
            out.push("1 DEAT".into());
            if !p.death_date.trim().is_empty() {
                push_value(&mut out, 2, "DATE", p.death_date.trim());
            }
            if !dp.is_empty() {
                push_value(&mut out, 2, "PLAC", &dp);
            }
        }
        if !p.death_cemetery.trim().is_empty() {
            out.push("1 BURI".into());
            push_value(&mut out, 2, "PLAC", p.death_cemetery.trim());
        }
        for r in db.list_residences(p.id)? {
            out.push("1 RESI".into());
            if !r.date_from.trim().is_empty() {
                push_value(&mut out, 2, "DATE", r.date_from.trim());
            }
            let addr = [r.street.trim(), r.house_number.trim()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
            if !addr.is_empty() {
                push_value(&mut out, 2, "ADDR", &addr);
            }
            let pl = place(&[&r.city, &r.region, &r.country]);
            if !pl.is_empty() {
                push_value(&mut out, 2, "PLAC", &pl);
            }
        }
        if !p.notes.trim().is_empty() {
            push_value(&mut out, 1, "NOTE", p.notes.trim());
        }
        for i in fams_of.get(&p.id).into_iter().flatten() {
            out.push(format!("1 FAMS {}", fam_ptr(*i)));
        }
        if let Some(i) = famc_of.get(&p.id) {
            out.push(format!("1 FAMC {}", fam_ptr(*i)));
        }
    }
    for (i, f) in fams.iter().enumerate() {
        out.push(format!("0 {} FAM", fam_ptr(i)));
        if let Some(h) = f.husband.and_then(|h| ptr.get(&h)) {
            out.push(format!("1 HUSB {h}"));
        }
        if let Some(w) = f.wife.and_then(|w| ptr.get(&w)) {
            out.push(format!("1 WIFE {w}"));
        }
        for c in f.children.iter().filter_map(|c| ptr.get(c)) {
            out.push(format!("1 CHIL {c}"));
        }
        if !f.date.trim().is_empty() || !f.place.trim().is_empty() {
            out.push("1 MARR".into());
            if !f.date.trim().is_empty() {
                push_value(&mut out, 2, "DATE", f.date.trim());
            }
            if !f.place.trim().is_empty() {
                push_value(&mut out, 2, "PLAC", f.place.trim());
            }
        }
    }
    out.push("0 TRLR".into());
    Ok(format!("\u{feff}{}\r\n", out.join("\r\n")))
}
