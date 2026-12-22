// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use std::collections::{HashMap, HashSet};
use std::path::Path;

use nosse_core::{Relation, RelationKind, Residence, Tree};
use nosse_db::Db;
use uuid::Uuid;

use crate::model::{ImportError, ImportSource};

#[derive(Debug, Default, PartialEq)]
pub struct CommitResult {
    pub added: usize,
    /// People skipped because the tree already contains them (the same GEDCOM identifier).
    pub skipped_existing: usize,
    pub spouse_links: usize,
    pub child_links: usize,
    pub warnings: Vec<String>,
}

/// Saves the selected people (`selected` = indexes into `src.persons`) to the tree. Call it inside a transaction
/// (`Db::with_transaction`): an error midway rolls everything back.
///
/// Rules: relationships arise ONLY between people selected for import (and those already
/// in the tree, if they were selected); a person with a known GEDCOM identifier already present in the tree
/// is skipped without overwriting data, but takes part in relationships; every person gets a folder.
pub fn commit(db: &Db, data_dir: &Path, tree: &Tree, src: &ImportSource, selected: &[usize]) -> Result<CommitResult, ImportError> {
    let mut res = CommitResult::default();
    let mut ids: HashMap<String, Uuid> = HashMap::new();
    let mut seen = HashSet::new();

    for &idx in selected {
        let Some(ip) = src.persons.get(idx) else {
            return Err(ImportError::Invalid(format!("Nieprawidłowy numer osoby: {idx}.")));
        };
        if !seen.insert(idx) || !ip.is_usable() {
            continue;
        }
        if !ip.source_id.is_empty() {
            if let Some(existing) = db.find_person_by_gedcom(tree.id, &ip.source_id)? {
                ids.insert(ip.source_id.clone(), existing);
                res.skipped_existing += 1;
                continue;
            }
        }
        let person = ip.to_person();
        db.insert_person(&person)?;
        let folder =
            match db.create_person_folder(data_dir, &tree.folder, &person.first_name, &person.last_name, person.birth_year, person.id) {
                Ok(rel) => rel,
                Err(e) => {
                    res.warnings.push(format!("{}: nie udało się utworzyć folderu ({e}).", ip.display_name()));
                    String::new()
                }
            };
        db.add_person_to_tree(tree.id, person.id, &folder)?;
        if !ip.source_id.is_empty() {
            db.set_gedcom_id(tree.id, person.id, &ip.source_id)?;
            ids.insert(ip.source_id.clone(), person.id);
        }
        for r in &ip.residences {
            db.save_residence(&Residence {
                id: Uuid::now_v7(),
                person_id: person.id,
                street: r.street.clone(),
                house_number: String::new(),
                flat_number: String::new(),
                city: r.city.clone(),
                region: r.region.clone(),
                country: r.country.clone(),
                latitude: None,
                longitude: None,
                date_from: r.date.clone(),
                date_to: String::new(),
                reason: if r.reason.is_empty() { "Unknown".into() } else { r.reason.clone() },
                ..Default::default()
            })?;
        }
        res.added += 1;
    }

    for fam in &src.families {
        let h = fam.husband.as_ref().and_then(|k| ids.get(k)).copied();
        let w = fam.wife.as_ref().and_then(|k| ids.get(k)).copied();
        if let (Some(h), Some(w)) = (h, w) {
            match db.add_relationship_ext(h, w, RelationKind::Spouse, &fam.marriage_date, &fam.marriage_place) {
                Ok((_, created)) => res.spouse_links += created as usize,
                Err(e) => res.warnings.push(format!("Małżeństwo pominięte: {e}")),
            }
        }
        for child in fam.children.iter().filter_map(|k| ids.get(k).copied()) {
            for parent in [h, w].into_iter().flatten() {
                match db.link_relative(parent, child, Relation::Son, None) {
                    Ok(n) => res.child_links += n,
                    Err(e) => res.warnings.push(format!("Powiązanie rodzic–dziecko pominięte: {e}")),
                }
            }
        }
    }
    Ok(res)
}
