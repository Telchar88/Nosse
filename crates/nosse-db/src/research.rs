// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The research module: leads, questions, the search log, the review list, comments; mapping of former Ids.
//! Written through `raw_upsert`, deletion is soft (`deleted_at`).

use std::collections::{BTreeMap, HashSet};

use nosse_core::research::*;
use rusqlite::{params, OptionalExtension};
use uuid::Uuid;

use crate::rawsync::RawRow;
use crate::repo::{now, uuid_of, Db, DbError, Result};

fn opt(s: Option<String>) -> Option<Uuid> {
    s.filter(|x| !x.is_empty()).and_then(|x| Uuid::parse_str(&x).ok())
}
fn txt(v: &str) -> Option<String> {
    Some(v.trim().to_string())
}
fn s(v: &str) -> Option<String> {
    Some(v.to_string())
}

impl Db {
    fn put_row(&self, table: &str, id: Uuid, fields: Vec<(&str, Option<String>)>) -> Result<()> {
        let created: Option<String> =
            self.conn.query_row(&format!("SELECT created_at FROM {table} WHERE id = ?1"), [id.to_string()], |r| r.get(0)).optional()?;
        self.raw_upsert(
            table,
            &RawRow {
                id: id.to_string(),
                created_at: created.unwrap_or_else(now),
                modified_at: now(),
                deleted_at: None,
                fields: fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<BTreeMap<_, _>>(),
            },
        )
    }

    fn soft_delete(&self, table: &str, id: Uuid) -> Result<()> {
        let t = now();
        self.conn.execute(
            &format!("UPDATE {table} SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1 AND deleted_at IS NULL"),
            params![id.to_string(), t],
        )?;
        Ok(())
    }

    // ---------- tropy ----------

    fn leads_where(&self, clause: &str, arg: String) -> Result<Vec<LeadView>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT l.id, l.person_id, l.text, l.url, COALESCE(p.last_name || ' ' || p.first_name, '')
               FROM research_leads l LEFT JOIN persons p ON p.id = l.person_id WHERE l.deleted_at IS NULL AND {clause} ORDER BY l.created_at, l.id"
        ))?;
        let rows = st.query_map([arg], |r| {
            Ok(LeadView {
                lead: LeadRecord { id: uuid_of(r.get(0)?), person_id: uuid_of(r.get(1)?), text: r.get(2)?, url: r.get(3)? },
                person_name: r.get::<_, String>(4)?.trim().to_string(),
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn list_leads(&self, person_id: Uuid) -> Result<Vec<LeadRecord>> {
        Ok(self.leads_where("l.person_id = ?1", person_id.to_string())?.into_iter().map(|v| v.lead).collect())
    }

    /// All leads of the tree's people (the "whole tree" view).
    pub fn list_tree_leads(&self, tree_id: Uuid) -> Result<Vec<LeadView>> {
        self.leads_where(
            "l.person_id IN (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)",
            tree_id.to_string(),
        )
    }

    pub fn save_lead(&self, l: &LeadRecord) -> Result<()> {
        if l.text.trim().is_empty() && l.url.trim().is_empty() {
            return Err(DbError::Invalid("Podaj opis albo adres tropu.".into()));
        }
        self.put_row(
            "research_leads",
            l.id,
            vec![("person_id", Some(l.person_id.to_string())), ("text", txt(&l.text)), ("url", txt(&l.url))],
        )
    }

    pub fn delete_lead(&self, id: Uuid) -> Result<()> {
        self.soft_delete("research_leads", id)
    }

    // ---------- pytania badawcze ----------

    pub fn list_questions(&self, person_id: Uuid) -> Result<Vec<QuestionRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, person_id, question, status, answer, created_on, closed_on FROM research_questions WHERE person_id = ?1 AND deleted_at IS NULL ORDER BY created_at, id",
        )?;
        let rows = st.query_map([person_id.to_string()], |r| {
            Ok(QuestionRecord {
                id: uuid_of(r.get(0)?),
                person_id: uuid_of(r.get(1)?),
                question: r.get(2)?,
                status: r.get(3)?,
                answer: r.get(4)?,
                created_on: r.get(5)?,
                closed_on: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn save_question(&self, q: &QuestionRecord) -> Result<()> {
        if q.question.trim().is_empty() {
            return Err(DbError::Invalid("Wpisz pytanie.".into()));
        }
        if !QUESTION_STATUSES.contains(&q.status.as_str()) {
            return Err(DbError::Invalid(format!("Nieznany stan pytania: {}.", q.status)));
        }
        if q.status == "Answered" && q.answer.trim().is_empty() {
            return Err(DbError::Invalid("Pytanie rozstrzygnięte wymaga wpisanego ustalenia.".into()));
        }
        self.put_row(
            "research_questions",
            q.id,
            vec![
                ("person_id", Some(q.person_id.to_string())),
                ("question", txt(&q.question)),
                ("status", txt(&q.status)),
                ("answer", s(&q.answer)),
                ("created_on", txt(&q.created_on)),
                ("closed_on", txt(&q.closed_on)),
            ],
        )
    }

    /// Deletes a question and detaches it from log entries (the entries themselves stay).
    pub fn delete_question(&self, id: Uuid) -> Result<()> {
        let t = now();
        self.conn
            .execute("UPDATE research_log SET question_id = NULL, modified_at = ?2 WHERE question_id = ?1", params![id.to_string(), t])?;
        self.soft_delete("research_questions", id)
    }

    // ---------- the search log ----------

    pub fn list_log(&self, person_id: Uuid) -> Result<Vec<LogRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, person_id, question_id, searched_on, searched_where, outcome, notes, source_id FROM research_log WHERE person_id = ?1 AND deleted_at IS NULL ORDER BY created_at, id",
        )?;
        let rows = st.query_map([person_id.to_string()], |r| {
            Ok(LogRecord {
                id: uuid_of(r.get(0)?),
                person_id: uuid_of(r.get(1)?),
                question_id: opt(r.get(2)?),
                searched_on: r.get(3)?,
                searched_where: r.get(4)?,
                outcome: r.get(5)?,
                notes: r.get(6)?,
                source_id: opt(r.get(7)?),
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn save_log(&self, l: &LogRecord) -> Result<()> {
        if l.searched_where.trim().is_empty() {
            return Err(DbError::Invalid("Wpisz, gdzie szukano.".into()));
        }
        if !LOG_OUTCOMES.contains(&l.outcome.as_str()) {
            return Err(DbError::Invalid(format!("Nieznany wynik poszukiwań: {}.", l.outcome)));
        }
        self.put_row(
            "research_log",
            l.id,
            vec![
                ("person_id", Some(l.person_id.to_string())),
                ("question_id", l.question_id.map(|u| u.to_string())),
                ("searched_on", txt(&l.searched_on)),
                ("searched_where", txt(&l.searched_where)),
                ("outcome", txt(&l.outcome)),
                ("notes", s(&l.notes)),
                ("source_id", l.source_id.map(|u| u.to_string())),
            ],
        )
    }

    pub fn delete_log(&self, id: Uuid) -> Result<()> {
        self.soft_delete("research_log", id)
    }

    // ---------- the review list ----------

    pub fn list_review(&self, tree_id: Uuid) -> Result<Vec<ReviewView>> {
        let mut st = self.conn.prepare(
            "SELECT r.id, r.person_id, r.kind, r.description, r.status, r.origin, r.notes, r.created_on, r.resolved_on, COALESCE(p.last_name || ' ' || p.first_name, '')
               FROM review_items r LEFT JOIN persons p ON p.id = r.person_id
              WHERE r.deleted_at IS NULL AND r.person_id IN (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)
              ORDER BY r.created_at, r.id",
        )?;
        let rows = st.query_map([tree_id.to_string()], |r| {
            Ok(ReviewView {
                item: ReviewRecord {
                    id: uuid_of(r.get(0)?),
                    person_id: uuid_of(r.get(1)?),
                    kind: r.get(2)?,
                    description: r.get(3)?,
                    status: r.get(4)?,
                    origin: r.get(5)?,
                    notes: r.get(6)?,
                    created_on: r.get(7)?,
                    resolved_on: r.get(8)?,
                },
                person_name: r.get::<_, String>(9)?.trim().to_string(),
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn save_review(&self, r: &ReviewRecord) -> Result<()> {
        if !REVIEW_STATUSES.contains(&r.status.as_str()) {
            return Err(DbError::Invalid(format!("Nieznany stan pozycji: {}.", r.status)));
        }
        let today = now()[..10].to_string();
        let resolved = if r.status == "Open" {
            String::new()
        } else if r.resolved_on.is_empty() {
            today.clone()
        } else {
            r.resolved_on.clone()
        };
        self.put_row(
            "review_items",
            r.id,
            vec![
                ("person_id", Some(r.person_id.to_string())),
                ("kind", txt(&r.kind)),
                ("description", s(&r.description)),
                ("status", txt(&r.status)),
                ("origin", txt(&r.origin)),
                ("notes", s(&r.notes)),
                ("created_on", Some(if r.created_on.is_empty() { today } else { r.created_on.clone() })),
                ("resolved_on", Some(resolved)),
            ],
        )
    }

    pub fn delete_review(&self, id: Uuid) -> Result<()> {
        self.soft_delete("review_items", id)
    }

    /// Feeds the list from the data check: adds ONLY items that are not there yet — the key `person|kind|description` is taken
    /// from items in EVERY state, so something marked "fixed" or "skipped" does NOT come back on the next feed.
    /// The description is `code|arg|arg…` (translated in the UI). Returns the number added.
    pub fn seed_review_from_check(&self, tree_id: Uuid) -> Result<usize> {
        let issues = self.consistency_check(tree_id)?;
        let mut existing: HashSet<String> = HashSet::new();
        for v in self.list_review(tree_id)? {
            existing.insert(format!("{}|{}|{}", v.item.person_id, v.item.kind, v.item.description));
        }
        // should softly deleted items not come back either? A deletion is deliberate and may come back (the UI warns about it).
        let mut added = 0;
        for i in issues.iter().filter(|i| i.severity != "info") {
            let desc = std::iter::once(i.code.to_string()).chain(i.args.iter().cloned()).collect::<Vec<_>>().join("|");
            if !existing.insert(format!("{}|check|{}", i.person_id, desc)) {
                continue;
            }
            self.save_review(&ReviewRecord {
                id: Uuid::now_v7(),
                person_id: i.person_id,
                kind: "check".into(),
                description: desc,
                status: "Open".into(),
                origin: "kontrola".into(),
                notes: String::new(),
                created_on: String::new(),
                resolved_on: String::new(),
            })?;
            added += 1;
        }
        Ok(added)
    }

    // ---------- komentarze ----------

    pub fn list_comments(&self, person_id: Uuid) -> Result<Vec<CommentRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, person_id, text, author, created_on, updated_on, origin, external_id, external_status, external_version, remark
               FROM person_comments WHERE person_id = ?1 AND deleted_at IS NULL ORDER BY created_at, id",
        )?;
        let rows = st.query_map([person_id.to_string()], |r| {
            Ok(CommentRecord {
                id: uuid_of(r.get(0)?),
                person_id: uuid_of(r.get(1)?),
                text: r.get(2)?,
                author: r.get(3)?,
                created_on: r.get(4)?,
                updated_on: r.get(5)?,
                origin: r.get(6)?,
                external_id: r.get(7)?,
                external_status: r.get(8)?,
                external_version: r.get(9)?,
                remark: r.get(10)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// A manual edit of an external comment's text appends the old text to `remark` (nothing is lost).
    pub fn save_comment(&self, c: &CommentRecord) -> Result<()> {
        if c.text.trim().is_empty() {
            return Err(DbError::Invalid("Komentarz nie może być pusty.".into()));
        }
        let today = now()[..10].to_string();
        let prev: Option<(String, String)> = self
            .conn
            .query_row("SELECT text, remark FROM person_comments WHERE id = ?1 AND deleted_at IS NULL", [c.id.to_string()], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let mut remark = c.remark.clone();
        if let Some((old_text, old_remark)) = &prev {
            if !c.origin.is_empty() && old_text.trim() != c.text.trim() {
                remark = format!("{old_remark}{}[{today}] poprzednia treść: {old_text}", if old_remark.is_empty() { "" } else { "\n" });
            }
        }
        self.put_row(
            "person_comments",
            c.id,
            vec![
                ("person_id", Some(c.person_id.to_string())),
                ("text", s(&c.text)),
                ("author", txt(&c.author)),
                ("created_on", Some(if c.created_on.is_empty() { today.clone() } else { c.created_on.clone() })),
                ("updated_on", Some(if prev.is_some() { today } else { c.updated_on.clone() })),
                ("origin", txt(&c.origin)),
                ("external_id", txt(&c.external_id)),
                ("external_status", txt(&c.external_status)),
                ("external_version", c.external_version.map(|v| v.to_string())),
                ("remark", s(&remark)),
            ],
        )
    }

    pub fn delete_comment(&self, id: Uuid) -> Result<()> {
        self.soft_delete("person_comments", id)
    }

    // ---------- dawne identyfikatory ----------

    /// Remembers a mapping of former Ids (e.g. from MSSQL) to UUIDs; calling again overwrites.
    pub fn record_legacy_ids(&self, source: &str, table: &str, pairs: &[(i64, Uuid)]) -> Result<()> {
        let mut st = self.conn.prepare("INSERT OR REPLACE INTO legacy_ids (source, table_name, old_id, uuid) VALUES (?1, ?2, ?3, ?4)")?;
        for (old, id) in pairs {
            st.execute(params![source, table, old, id.to_string()])?;
        }
        Ok(())
    }

    pub fn legacy_id_map(&self, source: &str, table: &str) -> Result<std::collections::HashMap<i64, Uuid>> {
        let mut st = self.conn.prepare("SELECT old_id, uuid FROM legacy_ids WHERE source = ?1 AND table_name = ?2")?;
        let rows = st.query_map(params![source, table], |r| Ok((r.get::<_, i64>(0)?, uuid_of(r.get(1)?))))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}
