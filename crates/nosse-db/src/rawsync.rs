// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Raw access to records (all tables with a UUID) for comparing and merging databases.
//! A record's content is its fields (without id, timestamps and `hash`); we compute the hash from the fields ourselves,
//! so the other side does not have to reproduce hashes stored in the `hash` column.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{params_from_iter, types::Value};
use sha2::{Digest, Sha256};

use crate::repo::{now, Db, DbError, Result};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Text,
    Int,
    Real,
}

/// Tables taking part in synchronization, in dependency order (parents before children).
pub const TABLES: &[(&str, &[(&str, Col)])] = &[
    ("trees", &[("name", Col::Text), ("description", Col::Text), ("folder_name", Col::Text)]),
    (
        "persons",
        &[
            ("first_name", Col::Text),
            ("last_name", Col::Text),
            ("maiden_name", Col::Text),
            ("gender", Col::Text),
            ("birth_date", Col::Text),
            ("birth_year", Col::Int),
            ("birth_place", Col::Text),
            ("birth_country", Col::Text),
            ("birth_voivodeship", Col::Text),
            ("death_date", Col::Text),
            ("death_place", Col::Text),
            ("death_country", Col::Text),
            ("death_voivodeship", Col::Text),
            ("death_cemetery", Col::Text),
            ("notes", Col::Text),
            ("birth_street", Col::Text),
            ("birth_house_number", Col::Text),
            ("birth_flat_number", Col::Text),
            ("death_street", Col::Text),
            ("death_house_number", Col::Text),
            ("death_flat_number", Col::Text),
        ],
    ),
    ("tree_persons", &[("tree_id", Col::Text), ("person_id", Col::Text), ("folder_path", Col::Text), ("gedcom_id", Col::Text)]),
    (
        "sources",
        &[
            ("name", Col::Text),
            ("kind", Col::Text),
            ("file_path", Col::Text),
            ("url", Col::Text),
            ("notes", Col::Text),
            ("person_id", Col::Text),
            ("repository", Col::Text),
            ("reference", Col::Text),
            ("accessed_at", Col::Text),
        ],
    ),
    (
        "relationships",
        &[
            ("person1_id", Col::Text),
            ("person2_id", Col::Text),
            ("kind", Col::Text),
            ("date", Col::Text),
            ("place", Col::Text),
            ("notes", Col::Text),
            ("source_id", Col::Text),
        ],
    ),
    (
        "residences",
        &[
            ("person_id", Col::Text),
            ("street", Col::Text),
            ("house_number", Col::Text),
            ("flat_number", Col::Text),
            ("city", Col::Text),
            ("region", Col::Text),
            ("country", Col::Text),
            ("latitude", Col::Real),
            ("longitude", Col::Real),
            ("date_from", Col::Text),
            ("date_to", Col::Text),
            ("reason", Col::Text),
            ("year_from", Col::Int),
            ("year_to", Col::Int),
            ("reason_details", Col::Text),
            ("notes", Col::Text),
            ("source_id", Col::Text),
        ],
    ),
    (
        "events",
        &[
            ("person_id", Col::Text),
            ("kind", Col::Text),
            ("date", Col::Text),
            ("place", Col::Text),
            ("notes", Col::Text),
            ("source_id", Col::Text),
        ],
    ),
    (
        "event_participants",
        &[
            ("role", Col::Text),
            ("person_id", Col::Text),
            ("name", Col::Text),
            ("event_id", Col::Text),
            ("relationship_id", Col::Text),
            ("notes", Col::Text),
        ],
    ),
    ("research_leads", &[("person_id", Col::Text), ("text", Col::Text), ("url", Col::Text)]),
    (
        "research_questions",
        &[
            ("person_id", Col::Text),
            ("question", Col::Text),
            ("status", Col::Text),
            ("answer", Col::Text),
            ("created_on", Col::Text),
            ("closed_on", Col::Text),
        ],
    ),
    (
        "research_log",
        &[
            ("person_id", Col::Text),
            ("question_id", Col::Text),
            ("searched_on", Col::Text),
            ("searched_where", Col::Text),
            ("outcome", Col::Text),
            ("notes", Col::Text),
            ("source_id", Col::Text),
        ],
    ),
    (
        "review_items",
        &[
            ("person_id", Col::Text),
            ("kind", Col::Text),
            ("description", Col::Text),
            ("status", Col::Text),
            ("origin", Col::Text),
            ("notes", Col::Text),
            ("created_on", Col::Text),
            ("resolved_on", Col::Text),
        ],
    ),
    (
        "person_comments",
        &[
            ("person_id", Col::Text),
            ("text", Col::Text),
            ("author", Col::Text),
            ("created_on", Col::Text),
            ("updated_on", Col::Text),
            ("origin", Col::Text),
            ("external_id", Col::Text),
            ("external_status", Col::Text),
            ("external_version", Col::Int),
            ("remark", Col::Text),
        ],
    ),
    (
        "photo_face_marks",
        &[
            ("person_id", Col::Text),
            ("file_length", Col::Int),
            ("file_hash", Col::Text),
            ("file_name", Col::Text),
            ("x", Col::Int),
            ("y", Col::Int),
            ("w", Col::Int),
            ("h", Col::Int),
        ],
    ),
    (
        "face_embeddings",
        &[
            ("person_id", Col::Text),
            ("model_name", Col::Text),
            ("dim", Col::Int),
            ("vector_b64", Col::Text),
            ("is_negative", Col::Int),
            ("confirmed", Col::Int),
            ("quality", Col::Real),
            ("source_file", Col::Text),
            ("face_box", Col::Text),
            ("created_by", Col::Text),
        ],
    ),
    (
        "scan_books",
        &[
            ("folder_path", Col::Text),
            ("name", Col::Text),
            ("file_count", Col::Int),
            ("last_file_name", Col::Text),
            ("last_page", Col::Int),
            ("last_opened_at", Col::Text),
        ],
    ),
    ("scan_files", &[("book_id", Col::Text), ("file_name", Col::Text), ("sort_index", Col::Int), ("missing", Col::Int)]),
    ("scan_bookmarks", &[("book_id", Col::Text), ("file_name", Col::Text), ("page", Col::Int), ("kind", Col::Text), ("note", Col::Text)]),
    (
        "media_files",
        &[
            ("person_id", Col::Text),
            ("file_path", Col::Text),
            ("kind", Col::Text),
            ("description", Col::Text),
            ("date", Col::Text),
            ("certificate_type", Col::Text),
            ("sha256", Col::Text),
            ("size", Col::Int),
        ],
    ),
];

fn spec(table: &str) -> Result<&'static [(&'static str, Col)]> {
    TABLES.iter().find(|(t, _)| *t == table).map(|(_, c)| *c).ok_or_else(|| DbError::Invalid(format!("Nieznana tabela: {table}")))
}

/// A record as a map of fields (a `None` value = NULL). `deleted_at` separately.
#[derive(Debug, Clone, PartialEq)]
pub struct RawRow {
    pub id: String,
    pub created_at: String,
    pub modified_at: String,
    pub deleted_at: Option<String>,
    pub fields: BTreeMap<String, Option<String>>,
}

impl RawRow {
    /// Fields to compare: the content + the pseudo-field `deleted` ("1" when deleted).
    pub fn compare_fields(&self) -> BTreeMap<String, Option<String>> {
        let mut m = self.fields.clone();
        m.insert("deleted".into(), self.deleted_at.as_ref().map(|_| "1".to_string()));
        m
    }
}

/// A record's content hash: SHA-256 of `field=value\0` in `TABLES` order (NULL written as `\u{1}`).
pub fn canonical_hash(table: &str, fields: &BTreeMap<String, Option<String>>) -> String {
    let mut h = Sha256::new();
    let cols = spec(table).unwrap_or(&[]);
    for (name, _) in cols {
        h.update(name.as_bytes());
        h.update(b"=");
        match fields.get(*name).and_then(|v| v.as_deref()) {
            Some(v) => h.update(v.as_bytes()),
            None => h.update([1u8]),
        }
        h.update([0u8]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl Db {
    /// All records of a table (including deleted ones).
    pub fn raw_rows(&self, table: &str) -> Result<Vec<RawRow>> {
        let cols = spec(table)?;
        let names: Vec<&str> = cols.iter().map(|(n, _)| *n).collect();
        let sql = format!("SELECT id, created_at, modified_at, deleted_at, {} FROM {table} ORDER BY id", names.join(", "));
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map([], |r| {
            let mut fields = BTreeMap::new();
            for (i, (name, kind)) in cols.iter().enumerate() {
                let v: Value = r.get(4 + i)?;
                let s = match (v, kind) {
                    (Value::Null, _) => None,
                    (Value::Integer(n), _) => Some(n.to_string()),
                    (Value::Real(f), _) => Some(f.to_string()),
                    (Value::Text(t), _) => Some(t),
                    (Value::Blob(_), _) => None,
                };
                fields.insert((*name).to_string(), s);
            }
            Ok(RawRow { id: r.get(0)?, created_at: r.get(1)?, modified_at: r.get(2)?, deleted_at: r.get(3)?, fields })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Inserts or updates a record as a whole (including the deletion marker). `modified_at` = now.
    pub fn raw_upsert(&self, table: &str, row: &RawRow) -> Result<()> {
        let cols = spec(table)?;
        let mut names = vec!["id", "created_at", "modified_at", "hash", "deleted_at"];
        names.extend(cols.iter().map(|(n, _)| *n));
        let mut values: Vec<Value> = vec![
            Value::Text(row.id.clone()),
            Value::Text(row.created_at.clone()),
            Value::Text(now()),
            Value::Text(canonical_hash(table, &row.fields)),
            row.deleted_at.clone().map(Value::Text).unwrap_or(Value::Null),
        ];
        for (name, kind) in cols {
            let raw = row.fields.get(*name).cloned().flatten();
            values.push(match (raw, kind) {
                (None, _) => Value::Null,
                (Some(s), Col::Text) => Value::Text(s),
                (Some(s), Col::Int) => Value::Integer(s.parse().map_err(|_| DbError::Invalid(format!("Zła liczba w polu {name}: {s}")))?),
                (Some(s), Col::Real) => Value::Real(s.parse().map_err(|_| DbError::Invalid(format!("Zła liczba w polu {name}: {s}")))?),
            });
        }
        let placeholders: Vec<String> = (1..=names.len()).map(|i| format!("?{i}")).collect();
        let updates: Vec<String> = names.iter().skip(1).map(|n| format!("{n} = excluded.{n}")).collect();
        let sql = format!(
            "INSERT INTO {table} ({}) VALUES ({}) ON CONFLICT(id) DO UPDATE SET {}",
            names.join(", "),
            placeholders.join(", "),
            updates.join(", ")
        );
        self.conn.execute(&sql, params_from_iter(values))?;
        Ok(())
    }

    // ---------- stan bazowy synchronizacji ----------

    /// Remembered versions of the partner's records: (table, id) -> fields as JSON.
    pub fn sync_base(&self, partner: &str) -> Result<HashMap<(String, String), String>> {
        let mut st = self.conn.prepare("SELECT table_name, record_id, snapshot FROM sync_state WHERE partner_db_id = ?1")?;
        let rows = st.query_map([partner], |r| Ok(((r.get::<_, String>(0)?, r.get::<_, String>(1)?), r.get::<_, String>(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn sync_base_put(&self, partner: &str, table: &str, id: &str, snapshot: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sync_state (partner_db_id, table_name, record_id, snapshot) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(partner_db_id, table_name, record_id) DO UPDATE SET snapshot = excluded.snapshot",
            rusqlite::params![partner, table, id, snapshot],
        )?;
        Ok(())
    }

    /// Remembers the state of all records at the moment of a package export; returns the export identifier
    /// (it goes into the manifest). We keep a few recent exports.
    pub fn sync_export_save(&self) -> Result<String> {
        let id = uuid::Uuid::now_v7().to_string();
        self.with_transaction(|db| {
            for (table, _) in TABLES {
                for row in db.raw_rows(table)? {
                    db.conn.execute(
                        "INSERT INTO sync_exports (export_id, table_name, record_id, snapshot) VALUES (?1, ?2, ?3, ?4)",
                        rusqlite::params![id, table, row.id, serde_json_snapshot(&row.compare_fields())],
                    )?;
                }
            }
            db.conn.execute("INSERT INTO sync_export_log (export_id, created_at) VALUES (?1, ?2)", rusqlite::params![id, now()])?;
            db.conn.execute(
                "DELETE FROM sync_exports WHERE export_id IN
                   (SELECT export_id FROM sync_export_log ORDER BY created_at DESC, export_id DESC LIMIT -1 OFFSET 5)",
                [],
            )?;
            db.conn.execute("DELETE FROM sync_export_log WHERE export_id NOT IN (SELECT DISTINCT export_id FROM sync_exports)", [])?;
            Ok(())
        })?;
        Ok(id)
    }

    pub fn sync_export_load(&self, export_id: &str) -> Result<HashMap<(String, String), String>> {
        let mut st = self.conn.prepare("SELECT table_name, record_id, snapshot FROM sync_exports WHERE export_id = ?1")?;
        let rows = st.query_map([export_id], |r| Ok(((r.get::<_, String>(0)?, r.get::<_, String>(1)?), r.get::<_, String>(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Clears synchronization data (partner state and remembered exports). Used on the database copy
    /// put into a package: a new database after import starts without someone else's exchange history.
    pub fn clear_sync_tables(&self) -> Result<()> {
        self.conn
            .execute_batch("DELETE FROM sync_state; DELETE FROM sync_exports; DELETE FROM sync_export_log; DELETE FROM legacy_ids;")?;
        Ok(())
    }

    /// Saves the current state of ALL records as a common starting point with the partner
    /// (after a full package import: both databases are then identical).
    pub fn sync_base_seed_from_self(&self, partner: &str) -> Result<usize> {
        let mut n = 0;
        for (table, _) in TABLES {
            for row in self.raw_rows(table)? {
                let snap = serde_json_snapshot(&row.compare_fields());
                self.sync_base_put(partner, table, &row.id, &snap)?;
                n += 1;
            }
        }
        Ok(n)
    }
}

/// Fields as JSON (keys sorted); without a dependency on serde_json in this module.
pub fn serde_json_snapshot(fields: &BTreeMap<String, Option<String>>) -> String {
    let esc = |s: &str| {
        let mut o = String::from("\"");
        for c in s.chars() {
            match c {
                '"' => o.push_str("\\\""),
                '\\' => o.push_str("\\\\"),
                '\n' => o.push_str("\\n"),
                '\r' => o.push_str("\\r"),
                '\t' => o.push_str("\\t"),
                c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
                c => o.push(c),
            }
        }
        o.push('"');
        o
    };
    let parts: Vec<String> =
        fields.iter().map(|(k, v)| format!("{}:{}", esc(k), v.as_deref().map(esc).unwrap_or_else(|| "null".into()))).collect();
    format!("{{{}}}", parts.join(","))
}
