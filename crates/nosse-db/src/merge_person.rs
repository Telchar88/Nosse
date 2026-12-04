// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Merging two records of the same person (IRREVERSIBLE for the user; deletion in the database is soft).
//! Rules: relationships must be REPOINTED before the person disappears; after repointing, "to self"
//! relationships and duplicates are removed (for a marriage the key is independent of husband/wife order); all tables
//! linked to the person are moved; empty fields of the kept record are FILLED from the removed one (nothing is overwritten), and notes are
//! joined with a marker. FILES ON DISK ARE NOT TOUCHED — file records keep pointing to the removed person's folder.
//! The preview (`dry_run`) performs the WHOLE operation and rolls back the transaction, so its numbers are exact.

use std::collections::HashMap;

use serde::Serialize;
use uuid::Uuid;

use crate::repo::{now, Db, DbError, Result};

/// Tables with a column pointing at a person (repointed wholesale).
const PERSON_TABLES: [(&str, &str); 11] = [
    ("residences", "person_id"),
    ("events", "person_id"),
    ("media_files", "person_id"),
    ("sources", "person_id"),
    ("research_leads", "person_id"),
    ("research_questions", "person_id"),
    ("research_log", "person_id"),
    ("review_items", "person_id"),
    ("person_comments", "person_id"),
    ("photo_face_marks", "person_id"),
    ("face_embeddings", "person_id"),
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MergeReport {
    pub keep: String,
    pub remove: String,
    /// Person fields filled in from the removed record (column names).
    pub filled_fields: Vec<String>,
    pub notes_appended: bool,
    pub trees_moved: usize,
    pub trees_dropped: usize,
    pub relationships_moved: usize,
    pub relationships_merged: usize,
    pub self_relations_removed: usize,
    /// Przeniesione rekordy: (tabela, liczba).
    pub moved: Vec<(String, usize)>,
    pub media_duplicates_dropped: usize,
    pub participants_repointed: usize,
    /// Warnings (e.g. different maiden names, different birth dates).
    pub warnings: Vec<String>,
}

fn rel_key(kind: &str, a: &str, b: &str) -> String {
    // a marriage regardless of order; parent–child and others keep the order
    if kind == "Spouse" && a > b {
        format!("{kind}|{b}|{a}")
    } else {
        format!("{kind}|{a}|{b}")
    }
}

impl Db {
    /// Merges `remove` into `keep`. With `dry_run` it does everything and ROLLS BACK the transaction (a preview).
    pub fn merge_persons(&self, keep: Uuid, remove: Uuid, dry_run: bool) -> Result<MergeReport> {
        if keep == remove {
            return Err(DbError::Invalid("Nie można scalić osoby z samą sobą.".into()));
        }
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let result = self.merge_inner(keep, remove);
        match (&result, dry_run) {
            (Ok(_), false) => self.conn.execute_batch("COMMIT")?,
            _ => {
                let _ = self.conn.execute_batch("ROLLBACK");
            }
        }
        result
    }

    fn merge_inner(&self, keep: Uuid, remove: Uuid) -> Result<MergeReport> {
        let (k, r) = (keep.to_string(), remove.to_string());
        let (pk, pr) = match (self.get_person(keep)?, self.get_person(remove)?) {
            (Some(a), Some(b)) => (a, b),
            _ => return Err(DbError::Invalid("Nie ma jednej z osób (może już została usunięta).".into())),
        };
        let t = now();
        let mut rep = MergeReport { keep: k.clone(), remove: r.clone(), ..Default::default() };

        // 1. Filling empty fields of the kept record (without overwriting).
        let mut merged = pk.clone();
        macro_rules! fill {
            ($($f:ident),* $(,)?) => { $( if merged.$f.trim().is_empty() && !pr.$f.trim().is_empty() { merged.$f = pr.$f.clone(); rep.filled_fields.push(stringify!($f).to_string()); } )* };
        }
        fill!(
            first_name,
            last_name,
            maiden_name,
            birth_date,
            birth_place,
            birth_country,
            birth_voivodeship,
            death_date,
            death_place,
            death_country,
            death_voivodeship,
            death_cemetery
        );
        if merged.gender == nosse_core::Gender::Unknown && pr.gender != nosse_core::Gender::Unknown {
            merged.gender = pr.gender;
            rep.filled_fields.push("gender".into());
        }
        if merged.birth_year.is_none() && pr.birth_year.is_some() {
            merged.birth_year = pr.birth_year;
            rep.filled_fields.push("birth_year".into());
        }
        // The birth/death address is moved AS A WHOLE BLOCK and only when the kept one's is empty (otherwise an address stitched from two would result).
        let blank = |a: &str, b: &str, c: &str| a.trim().is_empty() && b.trim().is_empty() && c.trim().is_empty();
        if blank(&pk.birth_street, &pk.birth_house_number, &pk.birth_flat_number)
            && !blank(&pr.birth_street, &pr.birth_house_number, &pr.birth_flat_number)
        {
            (merged.birth_street, merged.birth_house_number, merged.birth_flat_number) =
                (pr.birth_street.clone(), pr.birth_house_number.clone(), pr.birth_flat_number.clone());
            rep.filled_fields.push("birth_address".into());
        }
        if blank(&pk.death_street, &pk.death_house_number, &pk.death_flat_number)
            && !blank(&pr.death_street, &pr.death_house_number, &pr.death_flat_number)
        {
            (merged.death_street, merged.death_house_number, merged.death_flat_number) =
                (pr.death_street.clone(), pr.death_house_number.clone(), pr.death_flat_number.clone());
            rep.filled_fields.push("death_address".into());
        }
        if !pr.notes.trim().is_empty() {
            merged.notes = format!(
                "{}{}[scalono z rekordu {}]\n{}",
                pk.notes.trim_end(),
                if pk.notes.trim().is_empty() { "" } else { "\n\n" },
                &r[..8],
                pr.notes.trim()
            );
            rep.notes_appended = true;
        }
        // Warnings about discrepancies (nothing is overwritten, but a human should know).
        let diff = |a: &str, b: &str| !a.trim().is_empty() && !b.trim().is_empty() && a.trim().to_lowercase() != b.trim().to_lowercase();
        if diff(&pk.maiden_name, &pr.maiden_name) {
            rep.warnings.push(format!("maiden:{}|{}", pk.maiden_name, pr.maiden_name));
        }
        if diff(&pk.birth_date, &pr.birth_date) {
            rep.warnings.push(format!("birth:{}|{}", pk.birth_date, pr.birth_date));
        }
        if diff(&pk.death_date, &pr.death_date) {
            rep.warnings.push(format!("death:{}|{}", pk.death_date, pr.death_date));
        }
        if merged != pk {
            self.update_person(&merged)?;
        }

        // 2. Tree membership: we move the missing ones, and detach the rest (copies in trees where the kept one already is).
        let mut st = self.conn.prepare("SELECT id, tree_id FROM tree_persons WHERE person_id = ?1 AND deleted_at IS NULL")?;
        let memberships: Vec<(String, String)> =
            st.query_map([&r], |x| Ok((x.get(0)?, x.get(1)?)))?.collect::<std::result::Result<_, _>>()?;
        for (tp_id, tree) in memberships {
            let has: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM tree_persons WHERE person_id = ?1 AND tree_id = ?2 AND deleted_at IS NULL",
                [&k, &tree],
                |x| x.get(0),
            )?;
            if has == 0 {
                self.conn
                    .execute("UPDATE tree_persons SET person_id = ?2, modified_at = ?3 WHERE id = ?1", rusqlite::params![tp_id, k, t])?;
                rep.trees_moved += 1;
            } else {
                self.conn
                    .execute("UPDATE tree_persons SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", rusqlite::params![tp_id, t])?;
                rep.trees_dropped += 1;
            }
        }

        // 3. Relationships: REPOINTING before the person is deleted.
        rep.relationships_moved = self.conn.execute(
            "UPDATE relationships SET person1_id = ?1, modified_at = ?3 WHERE person1_id = ?2 AND deleted_at IS NULL",
            rusqlite::params![k, r, t],
        )? + self.conn.execute(
            "UPDATE relationships SET person2_id = ?1, modified_at = ?3 WHERE person2_id = ?2 AND deleted_at IS NULL",
            rusqlite::params![k, r, t],
        )?;
        // relationships to self (e.g. merging a parent with a duplicate child) and duplicates
        rep.self_relations_removed = self.conn.execute(
            "UPDATE relationships SET deleted_at = ?1, modified_at = ?1 WHERE person1_id = person2_id AND deleted_at IS NULL AND person1_id = ?2",
            rusqlite::params![t, k],
        )?;
        let mut st = self.conn.prepare(
            "SELECT id, person1_id, person2_id, kind, date, place, notes, COALESCE(source_id, '') FROM relationships
              WHERE (person1_id = ?1 OR person2_id = ?1) AND deleted_at IS NULL ORDER BY created_at, id",
        )?;
        type Rel = (String, String, String, String, String, String, String, String);
        let rels: Vec<Rel> = st
            .query_map([&k], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?, x.get(4)?, x.get(5)?, x.get(6)?, x.get(7)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let mut primary: HashMap<String, Rel> = HashMap::new();
        for rel in rels {
            let key = rel_key(&rel.3, &rel.1, &rel.2);
            match primary.get_mut(&key) {
                None => {
                    primary.insert(key, rel);
                }
                Some(p) => {
                    // a duplicate: we fill the main relationship's empty date/place/notes/source from the duplicate, and repoint the witnesses
                    let (date, place, notes, source) = (
                        if p.4.trim().is_empty() { rel.4.clone() } else { p.4.clone() },
                        if p.5.trim().is_empty() { rel.5.clone() } else { p.5.clone() },
                        if p.6.trim().is_empty() { rel.6.clone() } else { p.6.clone() },
                        if p.7.is_empty() { rel.7.clone() } else { p.7.clone() },
                    );
                    self.conn.execute(
                        "UPDATE relationships SET date = ?2, place = ?3, notes = ?4, source_id = NULLIF(?5, ''), modified_at = ?6 WHERE id = ?1",
                        rusqlite::params![p.0, date, place, notes, source, t],
                    )?;
                    self.conn.execute(
                        "UPDATE event_participants SET relationship_id = ?1, modified_at = ?3 WHERE relationship_id = ?2",
                        rusqlite::params![p.0, rel.0, t],
                    )?;
                    self.conn
                        .execute("UPDATE relationships SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", rusqlite::params![rel.0, t])?;
                    (p.4, p.5, p.6, p.7) = (date, place, notes, source);
                    rep.relationships_merged += 1;
                }
            }
        }

        // 4. Other tables linked to the person (file records: a duplicate by content — the same SHA-256 — is not doubled).
        for (table, col) in PERSON_TABLES {
            if table == "media_files" {
                let dropped = self.conn.execute(
                    "UPDATE media_files SET deleted_at = ?3, modified_at = ?3 WHERE person_id = ?2 AND deleted_at IS NULL AND sha256 <> ''
                       AND sha256 IN (SELECT sha256 FROM media_files WHERE person_id = ?1 AND deleted_at IS NULL)",
                    rusqlite::params![k, r, t],
                )?;
                rep.media_duplicates_dropped = dropped;
            }
            let n = self.conn.execute(
                &format!("UPDATE {table} SET {col} = ?1, modified_at = ?3 WHERE {col} = ?2 AND deleted_at IS NULL"),
                rusqlite::params![k, r, t],
            )?;
            if n > 0 {
                rep.moved.push((table.to_string(), n));
            }
        }
        // fact participants pointing at the removed person (godparents, witnesses) and the former identifiers
        rep.participants_repointed = self.conn.execute(
            "UPDATE event_participants SET person_id = ?1, modified_at = ?3 WHERE person_id = ?2 AND deleted_at IS NULL",
            rusqlite::params![k, r, t],
        )?;
        self.conn.execute("UPDATE legacy_ids SET uuid = ?1 WHERE uuid = ?2", rusqlite::params![k, r])?;

        // 5. Deleting (softly) the merged person's record.
        self.conn.execute("UPDATE persons SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", rusqlite::params![r, t])?;
        Ok(rep)
    }
}
