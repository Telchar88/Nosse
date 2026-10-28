// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Tree inspection through Excel: an `Inspekcja_drzewa.xlsx` sheet with the tree's people in which
//! GAPS are highlighted in yellow, and reading back the corrections typed into the sheet. People are identified by the UUID in column 1.
//! Columns: ID | First name | Surname | Father's name (info) | Mother's name (info) | Birth date | Marriage date | Death date | Address.
//! Corrections: only NON-EMPTY cells that differ from the database (an empty cell deletes nothing); the marriage date updates the existing
//! (first) marriage, the address — the first residence or creates a new one (reason "Unknown").

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use calamine::{open_workbook_auto, Reader};
use genea_db::{Db, RawRow};
use rust_xlsxwriter::{Format, Workbook};
use serde::Serialize;
use uuid::Uuid;

use crate::excel::cell_text;
use crate::model::ImportError;

pub const FILE_NAME: &str = "Inspekcja_drzewa.xlsx";
const HEADERS: [&str; 9] =
    ["ID", "Imię", "Nazwisko", "Imię ojca (info)", "Imię matki (info)", "Data ur.", "Data ślubu", "Data zgonu", "Adres"];

#[derive(Debug, Clone, Default, Serialize)]
pub struct SheetReport {
    pub persons: usize,
    /// The number of yellow cells (gaps).
    pub missing: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ApplyReport {
    pub rows_read: usize,
    pub persons_changed: usize,
    pub marriages_changed: usize,
    pub residences_changed: usize,
    pub residences_created: usize,
    /// Rows with a marriage date, but the person has no marriage in the database (skipped).
    pub marriage_skipped: usize,
    /// Rows whose ID does not belong to this tree (skipped).
    pub unknown_rows: usize,
    pub changes: Vec<String>,
    pub sheet: SheetReport,
}

fn err(e: impl std::fmt::Display) -> ImportError {
    ImportError::Invalid(e.to_string())
}

fn f(row: &RawRow, k: &str) -> String {
    row.fields.get(k).cloned().flatten().unwrap_or_default()
}

fn year_of(date: &str) -> Option<i64> {
    let b: Vec<char> = date.chars().collect();
    (0..b.len().saturating_sub(3)).find_map(|i| {
        let s: String = b[i..i + 4].iter().collect();
        let before_ok = i == 0 || !b[i - 1].is_ascii_digit();
        let after_ok = i + 4 >= b.len() || !b[i + 4].is_ascii_digit();
        (before_ok && after_ok && s.chars().all(|c| c.is_ascii_digit()))
            .then(|| s.parse::<i64>().ok())
            .flatten()
            .filter(|y| (1000..=2100).contains(y))
    })
}

/// The tree data the sheet needs, loaded once.
struct TreeData {
    persons: Vec<RawRow>,
    /// person -> first marriage (a Spouse relationship)
    marriage: HashMap<String, RawRow>,
    /// osoba -> pierwsze miejsce zamieszkania
    residence: HashMap<String, RawRow>,
    father: HashMap<String, String>,
    mother: HashMap<String, String>,
}

fn load(db: &Db, tree_id: Uuid) -> Result<TreeData, ImportError> {
    let live = |t: &str| -> Result<Vec<RawRow>, ImportError> {
        Ok(db.raw_rows(t).map_err(err)?.into_iter().filter(|r| r.deleted_at.is_none()).collect())
    };
    let tid = tree_id.to_string();
    let members: std::collections::HashSet<String> =
        live("tree_persons")?.into_iter().filter(|r| f(r, "tree_id") == tid).map(|r| f(&r, "person_id")).collect();
    let mut persons: Vec<RawRow> = live("persons")?.into_iter().filter(|p| members.contains(&p.id)).collect();
    persons.sort_by(|a, b| {
        (f(a, "last_name").to_lowercase(), f(a, "first_name").to_lowercase(), &a.id).cmp(&(
            f(b, "last_name").to_lowercase(),
            f(b, "first_name").to_lowercase(),
            &b.id,
        ))
    });
    let by_id: HashMap<String, &RawRow> = persons.iter().map(|p| (p.id.clone(), p)).collect();
    let (mut marriage, mut residence, mut father, mut mother) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
    for r in live("relationships")? {
        let (a, b) = (f(&r, "person1_id"), f(&r, "person2_id"));
        match f(&r, "kind").as_str() {
            "Spouse" => {
                for who in [&a, &b] {
                    if members.contains(who) {
                        marriage.entry(who.clone()).or_insert_with(|| r.clone());
                    }
                }
            }
            "ParentChild" => {
                if let (Some(parent), true) = (by_id.get(&a), members.contains(&b)) {
                    let name = f(parent, "first_name");
                    match f(parent, "gender").as_str() {
                        "Male" => {
                            father.entry(b.clone()).or_insert(name);
                        }
                        "Female" => {
                            mother.entry(b.clone()).or_insert(name);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    for r in live("residences")? {
        let p = f(&r, "person_id");
        if members.contains(&p) {
            residence.entry(p).or_insert(r);
        }
    }
    Ok(TreeData { persons, marriage, residence, father, mother })
}

/// Creates (overwrites) the inspection sheet at `path`. A file open in Excel yields an error asking to close it.
pub fn create_sheet(db: &Db, tree_id: Uuid, path: &Path) -> Result<SheetReport, ImportError> {
    let data = load(db, tree_id)?;
    let xl =
        |e: rust_xlsxwriter::XlsxError| err(format!("Nie można zapisać arkusza (czy plik nie jest otwarty w Excelu? Zamknij go): {e}"));
    let mut wb = Workbook::new();
    let head = Format::new().set_bold().set_background_color(0xDCEBE0);
    let text = Format::new().set_num_format("@");
    let yellow = Format::new().set_num_format("@").set_background_color(0xFFF2A8);
    let grey = Format::new().set_num_format("@").set_font_color(0x777777);
    let mut report = SheetReport { persons: data.persons.len(), ..Default::default() };
    {
        let ws = wb.add_worksheet();
        ws.set_name("Inspekcja").map_err(xl)?;
        for (c, h) in HEADERS.iter().enumerate() {
            ws.write_with_format(0, c as u16, *h, &head).map_err(xl)?;
        }
        for (i, w) in [38.0, 16.0, 20.0, 14.0, 14.0, 20.0, 20.0, 20.0, 28.0].iter().enumerate() {
            ws.set_column_width(i as u16, *w).map_err(xl)?;
        }
        for (n, p) in data.persons.iter().enumerate() {
            let r = n as u32 + 1;
            let marriage_date = data.marriage.get(&p.id).map(|m| f(m, "date")).unwrap_or_default();
            let address = data.residence.get(&p.id).map(|x| f(x, "city")).unwrap_or_default();
            ws.write_with_format(r, 0, p.id.as_str(), &grey).map_err(xl)?;
            ws.write_with_format(r, 3, data.father.get(&p.id).map(String::as_str).unwrap_or(""), &grey).map_err(xl)?;
            ws.write_with_format(r, 4, data.mother.get(&p.id).map(String::as_str).unwrap_or(""), &grey).map_err(xl)?;
            for (col, value) in [
                (1u16, f(p, "first_name")),
                (2, f(p, "last_name")),
                (5, f(p, "birth_date")),
                (6, marriage_date),
                (7, f(p, "death_date")),
                (8, address),
            ] {
                if value.trim().is_empty() {
                    report.missing += 1;
                    ws.write_with_format(r, col, "", &yellow).map_err(xl)?;
                } else {
                    ws.write_with_format(r, col, value.as_str(), &text).map_err(xl)?;
                }
            }
        }
        ws.set_freeze_panes(1, 0).map_err(xl)?;
        ws.autofilter(0, 0, data.persons.len() as u32, 8).map_err(xl)?;
    }
    {
        let ws = wb.add_worksheet();
        ws.set_name("Instrukcja").map_err(xl)?;
        let bold = Format::new().set_bold();
        ws.write_with_format(0, 0, "Jak używać arkusza inspekcji", &bold).map_err(xl)?;
        let lines = [
            "Żółte komórki to braki. Uzupełnij je (daty w dowolnym zapisie: 22 lutego 1968, ok. 1918, przed 1844) i w programie wybierz „Wprowadź poprawki z arkusza”.",
            "Nie zmieniaj kolumny ID (szara) i nie usuwaj wierszy. Kolumny „Imię ojca/matki” są tylko informacją i nie są wczytywane.",
            "Wczytywane są tylko NIEPUSTE komórki różne od bazy — pusta komórka niczego w bazie nie kasuje.",
            "Data ślubu zmienia datę istniejącego małżeństwa (pierwszego); jeśli osoba nie ma małżeństwa w bazie, wiersz jest pomijany.",
            "Adres (miejscowość) zmienia pierwsze miejsce zamieszkania osoby albo dodaje nowe.",
            "Plik nie może być otwarty w Excelu w chwili tworzenia ani wczytywania.",
        ];
        for (i, l) in lines.iter().enumerate() {
            ws.write(i as u32 + 1, 0, *l).map_err(xl)?;
        }
        ws.set_column_width(0, 130.0).map_err(xl)?;
    }
    wb.save(path).map_err(xl)?;
    Ok(report)
}

/// Reads corrections from the sheet into the database, then rebuilds the sheet (filled cells lose the yellow background).
pub fn apply_corrections(db: &Db, tree_id: Uuid, path: &Path) -> Result<ApplyReport, ImportError> {
    let mut wb = open_workbook_auto(path).map_err(|e| err(format!("Nie można otworzyć arkusza (czy nie jest otwarty w Excelu?): {e}")))?;
    let sheet = if wb.sheet_names().iter().any(|n| n == "Inspekcja") {
        "Inspekcja".to_string()
    } else {
        wb.sheet_names().first().cloned().ok_or_else(|| err("Plik jest pusty."))?
    };
    let range = wb.worksheet_range(&sheet).map_err(err)?;
    let data = load(db, tree_id)?;
    let persons: HashMap<String, RawRow> = data.persons.iter().map(|p| (p.id.clone(), p.clone())).collect();
    let mut rep = ApplyReport::default();
    let mut marriages: BTreeMap<String, RawRow> = BTreeMap::new(); // a marriage can appear in two rows
    db.with_transaction(|db| {
        for (n, row) in range.rows().enumerate().skip(1) {
            let cell = |i: usize| row.get(i).map(cell_text).unwrap_or_default();
            let id = cell(0);
            if id.is_empty() {
                continue;
            }
            rep.rows_read += 1;
            let Some(base) = persons.get(&id) else {
                rep.unknown_rows += 1;
                continue;
            };
            let label = format!("{} {}", f(base, "last_name"), f(base, "first_name")).trim().to_string();
            let mut p = base.clone();
            let mut changed = false;
            for (col, key, title) in [
                (1usize, "first_name", "imię"),
                (2, "last_name", "nazwisko"),
                (5, "birth_date", "data urodzenia"),
                (7, "death_date", "data zgonu"),
            ] {
                let v = cell(col);
                if !v.is_empty() && v != f(&p, key) {
                    rep.changes.push(format!("{label}: {title}: „{}” → „{v}”", f(&p, key)));
                    p.fields.insert(key.into(), Some(v.clone()));
                    if key == "birth_date" {
                        if let Some(y) = year_of(&v) {
                            p.fields.insert("birth_year".into(), Some(y.to_string()));
                        }
                    }
                    changed = true;
                }
            }
            if changed {
                db.raw_upsert("persons", &p)?;
                rep.persons_changed += 1;
            }
            let wedding = cell(6);
            if !wedding.is_empty() {
                match data.marriage.get(&id) {
                    None => rep.marriage_skipped += 1,
                    Some(m) => {
                        let current = marriages.get(&m.id).cloned().unwrap_or_else(|| m.clone());
                        if f(&current, "date") != wedding {
                            rep.changes.push(format!("{label}: data ślubu: „{}” → „{wedding}”", f(&current, "date")));
                            let mut m2 = current;
                            m2.fields.insert("date".into(), Some(wedding));
                            marriages.insert(m2.id.clone(), m2);
                        }
                    }
                }
            }
            let address = cell(8);
            if !address.is_empty() {
                match data.residence.get(&id) {
                    Some(r) if f(r, "city") != address => {
                        rep.changes.push(format!("{label}: adres: „{}” → „{address}”", f(r, "city")));
                        let mut r2 = r.clone();
                        r2.fields.insert("city".into(), Some(address));
                        db.raw_upsert("residences", &r2)?;
                        rep.residences_changed += 1;
                    }
                    Some(_) => {}
                    None => {
                        rep.changes.push(format!("{label}: adres: nowy wpis „{address}”"));
                        let mut fields: BTreeMap<String, Option<String>> = BTreeMap::new();
                        for k in [
                            "street",
                            "house_number",
                            "flat_number",
                            "region",
                            "country",
                            "date_from",
                            "date_to",
                            "reason_details",
                            "notes",
                        ] {
                            fields.insert(k.into(), Some(String::new()));
                        }
                        fields.insert("person_id".into(), Some(id.clone()));
                        fields.insert("city".into(), Some(address));
                        fields.insert("reason".into(), Some("Unknown".into()));
                        let now = chrono::Utc::now().to_rfc3339();
                        db.raw_upsert(
                            "residences",
                            &RawRow { id: Uuid::now_v7().to_string(), created_at: now.clone(), modified_at: now, deleted_at: None, fields },
                        )?;
                        rep.residences_created += 1;
                    }
                }
            }
            let _ = n;
        }
        for m in marriages.values() {
            db.raw_upsert("relationships", m)?;
            rep.marriages_changed += 1;
        }
        Ok(())
    })
    .map_err(err)?;
    drop(range);
    drop(wb);
    rep.sheet = create_sheet(db, tree_id, path)?;
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::year_of;

    #[test]
    fn rok_z_daty() {
        assert_eq!(year_of("22 lutego 1968"), Some(1968));
        assert_eq!(year_of("ok. 1918"), Some(1918));
        assert_eq!(year_of("przed 1844?"), Some(1844));
        assert_eq!(year_of("brak"), None);
        assert_eq!(year_of("12345"), None);
    }
}
