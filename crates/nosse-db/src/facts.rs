// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! A person's life facts: events, participants (godparents, witnesses) and sources.
//! Written through `raw_upsert` (the same columns and hash as in `.genpak` synchronization); deletion is soft (`deleted_at`).

use std::collections::BTreeMap;

use nosse_core::facts::*;
use rusqlite::{params, OptionalExtension};
use uuid::Uuid;

use crate::rawsync::RawRow;
use crate::repo::{now, uuid_of, Db, DbError, Result};

fn opt_uuid(s: Option<String>) -> Option<Uuid> {
    s.filter(|x| !x.is_empty()).and_then(|x| Uuid::parse_str(&x).ok())
}

fn txt(v: &str) -> Option<String> {
    Some(v.trim().to_string())
}

impl Db {
    /// Wstawia albo aktualizuje rekord (zachowuje `created_at`).
    fn put(&self, table: &str, id: Uuid, fields: Vec<(&str, Option<String>)>) -> Result<()> {
        let created: Option<String> =
            self.conn.query_row(&format!("SELECT created_at FROM {table} WHERE id = ?1"), [id.to_string()], |r| r.get(0)).optional()?;
        let row = RawRow {
            id: id.to_string(),
            created_at: created.unwrap_or_else(now),
            modified_at: now(),
            deleted_at: None,
            fields: fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<BTreeMap<_, _>>(),
        };
        self.raw_upsert(table, &row)
    }

    // ---------- sources ----------

    pub fn list_sources(&self) -> Result<Vec<SourceListItem>> {
        let mut st = self.conn.prepare(
            "SELECT s.id, s.name, s.kind, s.file_path, s.url, s.notes, s.person_id, s.repository, s.reference, s.accessed_at,
                    COALESCE(p.last_name || ' ' || p.first_name, ''),
                    (SELECT COUNT(*) FROM events e WHERE e.source_id = s.id AND e.deleted_at IS NULL)
                  + (SELECT COUNT(*) FROM relationships r WHERE r.source_id = s.id AND r.deleted_at IS NULL)
                  + (SELECT COUNT(*) FROM residences x WHERE x.source_id = s.id AND x.deleted_at IS NULL)
               FROM sources s LEFT JOIN persons p ON p.id = s.person_id
              WHERE s.deleted_at IS NULL ORDER BY s.name COLLATE NOCASE",
        )?;
        let rows = st.query_map([], |r| {
            Ok(SourceListItem {
                source: SourceRecord {
                    id: uuid_of(r.get(0)?),
                    name: r.get(1)?,
                    kind: r.get(2)?,
                    file_path: r.get(3)?,
                    url: r.get(4)?,
                    notes: r.get(5)?,
                    person_id: opt_uuid(r.get(6)?),
                    repository: r.get(7)?,
                    reference: r.get(8)?,
                    accessed_at: r.get(9)?,
                },
                person_name: r.get::<_, String>(10)?.trim().to_string(),
                uses: r.get::<_, i64>(11)? as usize,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn save_source(&self, s: &SourceRecord) -> Result<()> {
        if s.name.trim().is_empty() {
            return Err(DbError::Invalid("Źródło musi mieć nazwę.".into()));
        }
        self.put(
            "sources",
            s.id,
            vec![
                ("name", txt(&s.name)),
                ("kind", txt(&s.kind)),
                ("file_path", Some(s.file_path.trim().to_string())),
                ("url", txt(&s.url)),
                ("notes", Some(s.notes.clone())),
                ("person_id", s.person_id.map(|u| u.to_string())),
                ("repository", txt(&s.repository)),
                ("reference", txt(&s.reference)),
                ("accessed_at", txt(&s.accessed_at)),
            ],
        )
    }

    /// Deletes a source (softly) and detaches it from the facts that cited it.
    pub fn delete_source(&self, id: Uuid) -> Result<()> {
        let t = now();
        let id = id.to_string();
        for table in ["events", "relationships", "residences"] {
            self.conn.execute(&format!("UPDATE {table} SET source_id = NULL, modified_at = ?2 WHERE source_id = ?1"), params![id, t])?;
        }
        self.conn.execute("UPDATE sources SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", params![id, t])?;
        Ok(())
    }

    // ---------- zdarzenia i uczestnicy ----------

    pub fn list_events(&self, person_id: Uuid) -> Result<Vec<EventRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, person_id, kind, date, place, notes, source_id FROM events
              WHERE person_id = ?1 AND deleted_at IS NULL ORDER BY created_at, id",
        )?;
        let rows = st.query_map([person_id.to_string()], |r| {
            Ok(EventRecord {
                id: uuid_of(r.get(0)?),
                person_id: uuid_of(r.get(1)?),
                kind: r.get(2)?,
                date: r.get(3)?,
                place: r.get(4)?,
                notes: r.get(5)?,
                source_id: opt_uuid(r.get(6)?),
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Participants of an event (`column` = "event_id") or a marriage (`column` = "relationship_id").
    fn participants_by(&self, column: &str, owner: Uuid) -> Result<Vec<ParticipantRecord>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT id, role, person_id, name, notes FROM event_participants WHERE {column} = ?1 AND deleted_at IS NULL ORDER BY created_at, id"
        ))?;
        let rows = st.query_map([owner.to_string()], |r| {
            Ok(ParticipantRecord {
                id: Some(uuid_of(r.get(0)?)),
                role: r.get(1)?,
                person_id: opt_uuid(r.get(2)?),
                name: r.get(3)?,
                notes: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Replaces the owner's participants (softly deletes the existing ones, adds the new ones). Skips empty rows.
    fn replace_participants(&self, column: &str, owner: Uuid, list: &[ParticipantRecord]) -> Result<()> {
        let t = now();
        self.conn.execute(
            &format!("UPDATE event_participants SET deleted_at = ?2, modified_at = ?2 WHERE {column} = ?1 AND deleted_at IS NULL"),
            params![owner.to_string(), t],
        )?;
        for p in list {
            if p.person_id.is_none() && p.name.trim().is_empty() {
                continue;
            }
            let (event, rel) = if column == "event_id" { (Some(owner.to_string()), None) } else { (None, Some(owner.to_string())) };
            self.put(
                "event_participants",
                Uuid::now_v7(),
                vec![
                    ("role", txt(&p.role)),
                    ("person_id", p.person_id.map(|u| u.to_string())),
                    ("name", txt(&p.name)),
                    ("event_id", event),
                    ("relationship_id", rel),
                    ("notes", txt(&p.notes)),
                ],
            )?;
        }
        Ok(())
    }

    /// Zapisuje zdarzenie razem z uczestnikami (w jednej transakcji).
    pub fn save_event(&self, e: &EventRecord, participants: &[ParticipantRecord]) -> Result<()> {
        if e.kind.trim().is_empty() {
            return Err(DbError::Invalid("Podaj rodzaj zdarzenia.".into()));
        }
        self.with_transaction(|db| {
            db.put(
                "events",
                e.id,
                vec![
                    ("person_id", Some(e.person_id.to_string())),
                    ("kind", txt(&e.kind)),
                    ("date", txt(&e.date)),
                    ("place", txt(&e.place)),
                    ("notes", Some(e.notes.clone())),
                    ("source_id", e.source_id.map(|u| u.to_string())),
                ],
            )?;
            db.replace_participants("event_id", e.id, participants)
        })
    }

    pub fn delete_event(&self, id: Uuid) -> Result<()> {
        let t = now();
        let id = id.to_string();
        self.conn.execute(
            "UPDATE event_participants SET deleted_at = ?2, modified_at = ?2 WHERE event_id = ?1 AND deleted_at IS NULL",
            params![id, t],
        )?;
        self.conn.execute("UPDATE events SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", params![id, t])?;
        Ok(())
    }

    /// Marriage data (a Spouse relationship): date, place, notes, source and witnesses.
    pub fn save_marriage(
        &self,
        relationship_id: Uuid,
        date: &str,
        place: &str,
        notes: &str,
        source_id: Option<Uuid>,
        witnesses: &[ParticipantRecord],
    ) -> Result<()> {
        self.with_transaction(|db| {
            db.update_relationship(relationship_id, date.trim(), place.trim(), notes.trim())?;
            db.conn.execute(
                "UPDATE relationships SET source_id = ?2 WHERE id = ?1",
                params![relationship_id.to_string(), source_id.map(|u| u.to_string())],
            )?;
            db.replace_participants("relationship_id", relationship_id, witnesses)
        })
    }

    // ---------- a person's facts view ----------

    fn display_name(&self, id: Uuid) -> String {
        self.conn
            .query_row("SELECT last_name || ' ' || first_name FROM persons WHERE id = ?1", [id.to_string()], |r| r.get::<_, String>(0))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }

    fn source_name(&self, id: Option<Uuid>) -> String {
        id.and_then(|i| {
            self.conn
                .query_row("SELECT name FROM sources WHERE id = ?1 AND deleted_at IS NULL", [i.to_string()], |r| r.get::<_, String>(0))
                .ok()
        })
        .unwrap_or_default()
    }

    fn participant_views(&self, list: Vec<ParticipantRecord>) -> Vec<ParticipantView> {
        list.into_iter()
            .map(|p| ParticipantView {
                name: match p.person_id {
                    Some(id) => {
                        let n = self.display_name(id);
                        if n.is_empty() {
                            p.name.clone()
                        } else {
                            n
                        }
                    }
                    None => p.name.clone(),
                },
                role: p.role,
                person_id: p.person_id,
                notes: p.notes,
            })
            .collect()
    }

    /// A person's events and marriages as one list + "has a source" markers next to the birth/death date.
    /// `certified` (records among the files) is filled in by the application layer, because it requires checking the disk.
    pub fn person_facts(&self, person_id: Uuid) -> Result<FactsView> {
        let mut facts = Vec::new();
        for e in self.list_events(person_id)? {
            let participants = self.participant_views(self.participants_by("event_id", e.id)?);
            facts.push(FactView {
                owner: "event".into(),
                id: e.id,
                kind: e.kind,
                date: e.date,
                place: e.place,
                notes: e.notes,
                source_name: self.source_name(e.source_id),
                source_id: e.source_id,
                participants,
                other_person: None,
                certified: false,
            });
        }
        for m in self.family_of(person_id)?.into_iter().filter(|m| m.role == "spouse") {
            let source_id: Option<Uuid> = opt_uuid(
                self.conn
                    .query_row("SELECT source_id FROM relationships WHERE id = ?1", [m.relationship_id.to_string()], |r| r.get(0))
                    .optional()?
                    .flatten(),
            );
            let participants = self.participant_views(self.participants_by("relationship_id", m.relationship_id)?);
            facts.push(FactView {
                owner: "marriage".into(),
                id: m.relationship_id,
                kind: "Marriage".into(),
                date: m.date,
                place: m.place,
                notes: m.notes,
                source_name: self.source_name(source_id),
                source_id,
                participants,
                other_person: Some(PersonRef {
                    id: m.person.id,
                    name: format!("{} {}", m.person.last_name, m.person.first_name).trim().to_string(),
                }),
                certified: false,
            });
        }
        // The "has a source" marker: birth ← baptism/birth; death ← death, and when missing, burial.
        let has_source =
            |kinds: &[&str]| facts.iter().any(|f| f.owner == "event" && kinds.contains(&f.kind.as_str()) && f.source_id.is_some());
        let badge = |kinds: &[&str]| if has_source(kinds) { "source".to_string() } else { String::new() };
        let birth_badge = badge(&["Baptism", "Birth"]);
        let death_badge =
            if facts.iter().any(|f| f.owner == "event" && f.kind == "Death") { badge(&["Death"]) } else { badge(&["Burial"]) };
        Ok(FactsView { facts, birth_badge, death_badge })
    }
}
