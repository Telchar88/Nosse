// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Helper data for the lists in the main window.

use std::collections::HashMap;

use serde::Serialize;
use uuid::Uuid;

use crate::repo::{uuid_of, Db, Result};

/// A person's father's and mother's first names (for the people list columns); empty when the parent is not in the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParentNames {
    pub person_id: Uuid,
    pub father: String,
    pub mother: String,
}

/// A link between two people of a tree (for exports and reports).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelRow {
    pub id: Uuid,
    pub person1: Uuid,
    pub person2: Uuid,
    pub kind: String,
    pub date: String,
    pub place: String,
}

impl Db {
    /// All links whose BOTH ends belong to the tree.
    pub fn tree_relationships(&self, tree_id: Uuid) -> Result<Vec<RelRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, person1_id, person2_id, kind, date, place FROM relationships WHERE deleted_at IS NULL
                AND person1_id IN (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)
                AND person2_id IN (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)
              ORDER BY created_at, id",
        )?;
        let rows = st.query_map([tree_id.to_string()], |r| {
            Ok(RelRow {
                id: uuid_of(r.get(0)?),
                person1: uuid_of(r.get(1)?),
                person2: uuid_of(r.get(2)?),
                kind: r.get(3)?,
                date: r.get(4)?,
                place: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Parents' first names for the tree's people: a male parent = father, female = mother (the first of each sex).
    /// Computed with one query for the whole tree, so that filtering the list does not query the database.
    pub fn parent_names(&self, tree_id: Uuid) -> Result<Vec<ParentNames>> {
        let mut st = self.conn.prepare(
            "SELECT r.person2_id, p.gender, p.first_name
               FROM relationships r JOIN persons p ON p.id = r.person1_id
              WHERE r.kind = 'ParentChild' AND r.deleted_at IS NULL AND p.deleted_at IS NULL
                AND r.person2_id IN (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)
              ORDER BY r.created_at, r.id",
        )?;
        let rows = st.query_map([tree_id.to_string()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
        let mut map: HashMap<String, ParentNames> = HashMap::new();
        for row in rows {
            let (child, gender, first) = row?;
            let e = map.entry(child.clone()).or_insert_with(|| ParentNames {
                person_id: uuid_of(child),
                father: String::new(),
                mother: String::new(),
            });
            let first = first.split_whitespace().next().unwrap_or("").to_string();
            match gender.as_str() {
                "Male" if e.father.is_empty() => e.father = first,
                "Female" if e.mother.is_empty() => e.mother = first,
                _ => {}
            }
        }
        Ok(map.into_values().collect())
    }
}
