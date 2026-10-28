// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Propozycje uzupełnienia danych osób z odczytanego aktu.

use genea_core::{extract_year, Person};
use uuid::Uuid;

use crate::{err, AppState, Res};

#[derive(serde::Deserialize)]
pub struct FieldChange {
    person_id: Uuid,
    /// birth_date | birth_place | death_date | death_place
    field: String,
    value: String,
}

#[derive(serde::Deserialize)]
pub struct MarriageChange {
    relationship_id: Uuid,
    date: Option<String>,
    place: Option<String>,
    source_id: Option<Uuid>,
}

/// Zapisuje zatwierdzone przez człowieka zmiany z aktu. Data urodzenia ustawia też rok urodzenia; folderów NIE przemianowujemy
/// (po pkt 53 wersji Windows rozjazd nazwy to tylko kosmetyka, a przemianowanie przy okazji zapisu aktu byłoby niespodzianką).
#[tauri::command]
pub fn apply_act_changes(state: tauri::State<AppState>, changes: Vec<FieldChange>, marriages: Vec<MarriageChange>) -> Res<usize> {
    let db = state.db.lock().map_err(err)?;
    let mut n = 0;
    db.with_transaction(|db| {
        let mut people: std::collections::HashMap<Uuid, Person> = std::collections::HashMap::new();
        for c in &changes {
            if let std::collections::hash_map::Entry::Vacant(e) = people.entry(c.person_id) {
                if let Some(p) = db.get_person(c.person_id)? {
                    e.insert(p);
                }
            }
            let Some(p) = people.get_mut(&c.person_id) else { continue };
            match c.field.as_str() {
                "birth_date" => {
                    p.birth_date = c.value.clone();
                    if let Some(y) = extract_year(&c.value) {
                        p.birth_year = Some(y);
                    }
                }
                "birth_place" => p.birth_place = c.value.clone(),
                "death_date" => p.death_date = c.value.clone(),
                "death_place" => p.death_place = c.value.clone(),
                _ => continue,
            }
            n += 1;
        }
        for p in people.values() {
            db.update_person(p)?;
        }
        for mch in &marriages {
            let Some(mut row) =
                db.raw_rows("relationships")?.into_iter().find(|r| r.id == mch.relationship_id.to_string() && r.deleted_at.is_none())
            else {
                continue;
            };
            if let Some(d) = &mch.date {
                row.fields.insert("date".into(), Some(d.clone()));
            }
            if let Some(pl) = &mch.place {
                row.fields.insert("place".into(), Some(pl.clone()));
            }
            if let Some(s) = mch.source_id {
                row.fields.insert("source_id".into(), Some(s.to_string()));
            }
            db.raw_upsert("relationships", &row)?;
            n += 1;
        }
        Ok(())
    })
    .map_err(err)?;
    Ok(n)
}
