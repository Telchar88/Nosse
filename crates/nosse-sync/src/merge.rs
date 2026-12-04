// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Comparing and merging with a `.genpak` package (three-way synchronization, field by field).
//!
//! For each record (by UUID) we compare three versions: local, from the package, and the base
//! (what the partner had at the last merge). A field changed on one side only is
//! accepted automatically; changed on both sides to different values it is a conflict, which
//! the user resolves. Without a base version (the first comparison) every difference is a conflict.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use nosse_core::folders;
use nosse_db::{canonical_hash, serde_json_snapshot, Db, RawRow, TABLES};
use serde::{Deserialize, Serialize};

use crate::pack::{read_manifest, safe_relative, sha256_file, temp_path, Manifest, SyncError, DATABASE, FILES_DIR};

type Result<T> = std::result::Result<T, SyncError>;
type Fields = BTreeMap<String, Option<String>>;

#[derive(Debug, Clone, Serialize)]
pub struct FieldDiff {
    pub field: String,
    pub local: Option<String>,
    pub remote: Option<String>,
    /// "add" (rekord nowy), "take_remote", "keep_local" albo "conflict".
    pub resolution: String,
    /// For a conflict: the side with the later change date ("local" / "remote").
    pub suggested: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordDiff {
    /// `table:id`, the key into `Decisions`.
    pub key: String,
    pub table: String,
    pub id: String,
    pub label: String,
    /// "remote_only", "local_only", "remote_changed", "local_changed" albo "conflict".
    pub kind: String,
    pub fields: Vec<FieldDiff>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TableCounts {
    pub table: String,
    pub same: usize,
    pub remote_only: usize,
    pub local_only: usize,
    pub remote_changed: usize,
    pub local_changed: usize,
    pub conflicts: usize,
    /// Package records that already exist locally under a different identifier (the same link/file).
    pub duplicates: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncPlan {
    pub partner_db_id: String,
    pub partner_platform: String,
    pub pack_created_at: String,
    /// Whether we have a remembered state from the previous exchange (without it, differences are conflicts).
    pub has_base: bool,
    pub counts: Vec<TableCounts>,
    /// All records that differ (identical ones excluded).
    pub records: Vec<RecordDiff>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Decisions {
    /// `table:id` keys of records to skip (they stay unchanged and no state is remembered).
    pub skip: Vec<String>,
    /// `tabela:id:pole` -> "local" | "remote".
    pub choices: HashMap<String, String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct ApplyReport {
    pub added: usize,
    pub updated: usize,
    pub skipped: usize,
    pub files_copied: usize,
    pub folders_created: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Same,
    TakeRemote,
    KeepLocal,
    Conflict,
}

struct FieldResult {
    field: String,
    local: Option<String>,
    remote: Option<String>,
    state: State,
    /// The value after automatic merging (irrelevant for `Conflict`).
    merged: Option<String>,
}

struct Analysis {
    table: &'static str,
    id: String,
    local: Option<RawRow>,
    remote: Option<RawRow>,
    kind: &'static str,
    fields: Vec<FieldResult>,
    duplicate: bool,
}

pub struct SyncSession {
    remote: Db,
    tmp: PathBuf,
    pack: PathBuf,
    manifest: Manifest,
}

impl Drop for SyncSession {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.tmp);
    }
}

fn parse_snapshot(json: &str) -> Fields {
    serde_json::from_str::<BTreeMap<String, Option<String>>>(json).unwrap_or_default()
}

fn person_label(r: &RawRow) -> String {
    let g = |k: &str| r.fields.get(k).cloned().flatten().unwrap_or_default();
    let year = g("birth_year");
    let base = format!("{} {}", g("last_name"), g("first_name")).trim().to_string();
    if year.is_empty() {
        base
    } else {
        format!("{base} ({year})")
    }
}

impl SyncSession {
    /// Opens the package: checks the manifest and unpacks the database into a temporary file.
    pub fn open(pack: &Path) -> Result<SyncSession> {
        let manifest = read_manifest(pack)?;
        let mut zip = zip::ZipArchive::new(File::open(pack)?)?;
        let tmp = temp_path("sync.sqlite");
        io::copy(&mut zip.by_name(DATABASE)?, &mut File::create(&tmp)?)?;
        let remote = Db::open(&tmp)?;
        Ok(SyncSession { remote, tmp, pack: pack.to_path_buf(), manifest })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn analyze(&self, local: &Db) -> Result<(Vec<Analysis>, bool)> {
        if self.manifest.source_db_id == local.db_id()?.to_string() {
            return Err(SyncError::Invalid("To paczka z tej samej bazy; nie ma z czym porównywać.".into()));
        }
        let mut base = local.sync_base(&self.manifest.source_db_id)?;
        if base.is_empty() && self.manifest.origin_db_id.as_deref() == Some(local.db_id()?.to_string().as_str()) {
            // package vs. a copy imported from our own package: the common starting point is the state from that export
            if let Some(export_id) = &self.manifest.origin_export_id {
                base = local.sync_export_load(export_id)?;
            }
        }
        let has_base = !base.is_empty();
        let mut out = Vec::new();

        // natural keys of the local records (to detect duplicates under a different id)
        let mut natural: HashSet<String> = HashSet::new();
        for (table, _) in TABLES {
            for r in local.raw_rows(table)?.iter().filter(|r| r.deleted_at.is_none()) {
                if let Some(k) = natural_key(table, r) {
                    natural.insert(k);
                }
            }
        }

        for (table, _) in TABLES {
            let l_rows: HashMap<String, RawRow> = local.raw_rows(table)?.into_iter().map(|r| (r.id.clone(), r)).collect();
            let r_rows: HashMap<String, RawRow> = self.remote.raw_rows(table)?.into_iter().map(|r| (r.id.clone(), r)).collect();
            let mut ids: Vec<&String> = l_rows.keys().chain(r_rows.keys()).collect::<HashSet<_>>().into_iter().collect();
            ids.sort();
            for id in ids {
                let (l, r) = (l_rows.get(id), r_rows.get(id));
                let b = base.get(&((*table).to_string(), id.clone())).map(|s| parse_snapshot(s));
                let mut a = Analysis {
                    table,
                    id: id.clone(),
                    local: l.cloned(),
                    remote: r.cloned(),
                    kind: "same",
                    fields: vec![],
                    duplicate: false,
                };
                match (l, r) {
                    (None, Some(rr)) => {
                        a.kind = "remote_only";
                        if rr.deleted_at.is_none() && natural_key(table, rr).is_some_and(|k| natural.contains(&k)) {
                            a.duplicate = true;
                            a.kind = "same";
                        } else {
                            a.fields = rr
                                .compare_fields()
                                .into_iter()
                                .map(|(f, v)| FieldResult { field: f, local: None, remote: v.clone(), state: State::TakeRemote, merged: v })
                                .collect();
                        }
                    }
                    (Some(_), None) => a.kind = "local_only",
                    (Some(ll), Some(rr)) => {
                        let (lf, rf) = (ll.compare_fields(), rr.compare_fields());
                        let mut names: Vec<&String> = lf.keys().chain(rf.keys()).collect::<HashSet<_>>().into_iter().collect();
                        names.sort();
                        for f in names {
                            let (lv, rv) = (lf.get(f).cloned().flatten(), rf.get(f).cloned().flatten());
                            let (state, merged) = if lv == rv {
                                (State::Same, lv.clone())
                            } else if let Some(bf) = &b {
                                let bv = bf.get(f).cloned().flatten();
                                if lv == bv {
                                    (State::TakeRemote, rv.clone())
                                } else if rv == bv {
                                    (State::KeepLocal, lv.clone())
                                } else {
                                    (State::Conflict, None)
                                }
                            } else {
                                (State::Conflict, None)
                            };
                            a.fields.push(FieldResult { field: f.clone(), local: lv, remote: rv, state, merged });
                        }
                        // a deletion on one side and an edit on the other is a conflict, not a silent merge
                        let edits = |s: State| a.fields.iter().any(|f| f.field != "deleted" && f.state == s);
                        if let Some(d) = a.fields.iter().position(|f| f.field == "deleted") {
                            let st = a.fields[d].state;
                            if (st == State::TakeRemote && edits(State::KeepLocal)) || (st == State::KeepLocal && edits(State::TakeRemote))
                            {
                                a.fields[d].state = State::Conflict;
                            }
                        }
                        let any = |s: State| a.fields.iter().any(|f| f.state == s);
                        a.kind = if any(State::Conflict) {
                            "conflict"
                        } else if any(State::TakeRemote) {
                            "remote_changed"
                        } else if any(State::KeepLocal) {
                            "local_changed"
                        } else {
                            "same"
                        };
                    }
                    (None, None) => unreachable!(),
                }
                out.push(a);
            }
        }
        Ok((out, has_base))
    }

    /// Builds the plan (a diff report) without changing the database.
    pub fn plan(&self, local: &Db) -> Result<SyncPlan> {
        let (analyses, has_base) = self.analyze(local)?;
        let mut persons: HashMap<String, String> = HashMap::new();
        let mut trees: HashMap<String, String> = HashMap::new();
        for db in [&self.remote, local] {
            for r in db.raw_rows("persons")? {
                persons.insert(r.id.clone(), person_label(&r));
            }
            for r in db.raw_rows("trees")? {
                trees.insert(r.id.clone(), r.fields.get("name").cloned().flatten().unwrap_or_default());
            }
        }
        let mut counts: Vec<TableCounts> = TABLES.iter().map(|(t, _)| TableCounts { table: (*t).into(), ..Default::default() }).collect();
        let mut records = Vec::new();
        for a in &analyses {
            let c = counts.iter_mut().find(|c| c.table == a.table).unwrap();
            if a.duplicate {
                c.duplicates += 1;
                continue;
            }
            match a.kind {
                "same" => c.same += 1,
                "remote_only" => c.remote_only += 1,
                "local_only" => c.local_only += 1,
                "remote_changed" => c.remote_changed += 1,
                "local_changed" => c.local_changed += 1,
                _ => c.conflicts += 1,
            }
            if a.kind == "same" {
                continue;
            }
            let row = a.remote.as_ref().or(a.local.as_ref()).unwrap();
            let newer_remote = a.remote.as_ref().zip(a.local.as_ref()).is_some_and(|(r, l)| r.modified_at > l.modified_at);
            records.push(RecordDiff {
                key: format!("{}:{}", a.table, a.id),
                table: a.table.into(),
                id: a.id.clone(),
                label: label_of(a.table, row, &persons, &trees),
                kind: a.kind.into(),
                fields: a
                    .fields
                    .iter()
                    .filter(|f| f.state != State::Same)
                    .map(|f| FieldDiff {
                        field: f.field.clone(),
                        local: f.local.clone(),
                        remote: f.remote.clone(),
                        resolution: match (a.kind, f.state) {
                            ("remote_only", _) => "add",
                            (_, State::TakeRemote) => "take_remote",
                            (_, State::KeepLocal) => "keep_local",
                            _ => "conflict",
                        }
                        .into(),
                        suggested: if newer_remote { "remote" } else { "local" }.into(),
                    })
                    .collect(),
            });
        }
        Ok(SyncPlan {
            partner_db_id: self.manifest.source_db_id.clone(),
            partner_platform: self.manifest.source_platform.clone(),
            pack_created_at: self.manifest.created_at.clone(),
            has_base,
            counts,
            records,
        })
    }

    /// Stosuje scalenie: zmiany z paczki (nowe i zmienione rekordy) wg `decisions`, w jednej transakcji.
    /// Unpacks missing files from the package. Remembers the partner's state for records that were not skipped.
    pub fn apply(&self, local: &Db, data_dir: &Path, decisions: &Decisions) -> Result<ApplyReport> {
        let (analyses, _) = self.analyze(local)?;
        let skip: HashSet<&String> = decisions.skip.iter().collect();
        let mut report = ApplyReport::default();
        let partner = self.manifest.source_db_id.clone();

        // 1. all conflicts must be resolved (except skipped records)
        for a in &analyses {
            if skip.contains(&format!("{}:{}", a.table, a.id)) || a.kind != "conflict" {
                continue;
            }
            for f in a.fields.iter().filter(|f| f.state == State::Conflict) {
                match decisions.choices.get(&format!("{}:{}:{}", a.table, a.id, f.field)).map(String::as_str) {
                    Some("local") | Some("remote") => {}
                    _ => {
                        return Err(SyncError::Invalid(
                            "Rozstrzygnij wszystkie konflikty albo pomiń rekordy, których nie chcesz scalać.".into(),
                        ))
                    }
                }
            }
        }

        let mut touched_media: Vec<Fields> = Vec::new();
        let mut touched_tp: Vec<Fields> = Vec::new();

        local.with_transaction(|db| {
            for a in &analyses {
                let key = format!("{}:{}", a.table, a.id);
                if a.duplicate {
                    continue;
                }
                if skip.contains(&key) {
                    if matches!(a.kind, "remote_only" | "remote_changed" | "conflict") {
                        report.skipped += 1;
                    }
                    continue;
                }
                let write: Option<(RawRow, bool)> = match a.kind {
                    "remote_only" => a.remote.clone().map(|r| (r, true)),
                    "remote_changed" | "conflict" => {
                        let (l, r) = (a.local.as_ref().unwrap(), a.remote.as_ref().unwrap());
                        let mut fields = l.fields.clone();
                        let mut deleted = l.deleted_at.is_some();
                        for f in &a.fields {
                            let value = match f.state {
                                State::Conflict => match decisions.choices.get(&format!("{key}:{}", f.field)).map(String::as_str) {
                                    Some("remote") => f.remote.clone(),
                                    _ => f.local.clone(),
                                },
                                _ => f.merged.clone(),
                            };
                            if f.field == "deleted" {
                                deleted = value.is_some();
                            } else {
                                fields.insert(f.field.clone(), value);
                            }
                        }
                        let deleted_at = if deleted { r.deleted_at.clone().or(l.deleted_at.clone()).or(Some(chrono_now())) } else { None };
                        Some((
                            RawRow {
                                id: l.id.clone(),
                                created_at: l.created_at.clone(),
                                modified_at: l.modified_at.clone(),
                                deleted_at,
                                fields,
                            },
                            false,
                        ))
                    }
                    _ => None,
                };
                if let Some((row, is_new)) = write {
                    // unchanged relative to local (e.g. "local" chosen everywhere): we do not write
                    let unchanged = a.local.as_ref().is_some_and(|l| {
                        l.deleted_at.is_some() == row.deleted_at.is_some()
                            && canonical_hash(a.table, &l.fields) == canonical_hash(a.table, &row.fields)
                    });
                    if !unchanged {
                        db.raw_upsert(a.table, &row)?;
                        if is_new {
                            report.added += 1
                        } else {
                            report.updated += 1
                        }
                        if row.deleted_at.is_none() {
                            if a.table == "media_files" {
                                touched_media.push(row.fields.clone());
                            }
                            if a.table == "tree_persons" {
                                touched_tp.push(row.fields.clone());
                            }
                        }
                    }
                }
                if let Some(r) = &a.remote {
                    db.sync_base_put(&partner, a.table, &a.id, &serde_json_snapshot(&r.compare_fields()))?;
                }
            }
            Ok(())
        })?;

        // 2. person folders and files (outside the transaction; errors are warnings)
        for f in &touched_tp {
            let rel = f.get("folder_path").cloned().flatten().unwrap_or_default();
            if rel.is_empty() {
                continue;
            }
            match safe_relative(&rel) {
                Ok(p) => {
                    for sub in folders::SUBFOLDERS {
                        let dir = data_dir.join(&p).join(sub);
                        if !dir.exists() {
                            match fs::create_dir_all(&dir) {
                                Ok(()) => report.folders_created += 1,
                                Err(e) => report.warnings.push(format!("Nie udało się utworzyć folderu {rel}/{sub}: {e}")),
                            }
                        }
                    }
                }
                Err(e) => report.warnings.push(e.to_string()),
            }
        }
        if !touched_media.is_empty() {
            let mut zip = zip::ZipArchive::new(File::open(&self.pack)?)?;
            for f in &touched_media {
                let path = f.get("file_path").cloned().flatten().unwrap_or_default();
                let sha = f.get("sha256").cloned().flatten().unwrap_or_default();
                let rel = match safe_relative(&path) {
                    Ok(p) => p,
                    Err(e) => {
                        report.warnings.push(e.to_string());
                        continue;
                    }
                };
                let dest = data_dir.join(&rel);
                if dest.exists() {
                    if sha256_file(&dest)? != sha {
                        report.warnings.push(format!("Plik {path} istnieje lokalnie z inną zawartością; nie nadpisano."));
                    }
                    continue;
                }
                match zip.by_name(&format!("{FILES_DIR}{path}")) {
                    Ok(mut entry) => {
                        if let Some(parent) = dest.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        io::copy(&mut entry, &mut File::create(&dest)?)?;
                        if sha256_file(&dest)? != sha {
                            let _ = fs::remove_file(&dest);
                            report.warnings.push(format!("Plik {path} w paczce jest uszkodzony (zły skrót); pominięto."));
                        } else {
                            report.files_copied += 1;
                        }
                    }
                    Err(_) => report.warnings.push(format!("Brak pliku {path} w paczce (nie był dołączony przy eksporcie).")),
                }
            }
        }
        Ok(report)
    }
}

fn chrono_now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// A record's natural key: the same meaning under a different UUID means a duplicate, not a new record.
fn natural_key(table: &str, r: &RawRow) -> Option<String> {
    let g = |k: &str| r.fields.get(k).cloned().flatten().unwrap_or_default();
    match table {
        "tree_persons" => Some(format!("tp|{}|{}", g("tree_id"), g("person_id"))),
        "relationships" => {
            let (a, b) = (g("person1_id"), g("person2_id"));
            let kind = g("kind");
            let (a, b) = if kind == "Spouse" && a > b { (b, a) } else { (a, b) };
            Some(format!("rel|{kind}|{a}|{b}"))
        }
        "media_files" => Some(format!("media|{}|{}", g("person_id"), g("sha256"))),
        _ => None,
    }
}

fn label_of(table: &str, r: &RawRow, persons: &HashMap<String, String>, trees: &HashMap<String, String>) -> String {
    let g = |k: &str| r.fields.get(k).cloned().flatten().unwrap_or_default();
    let p = |k: &str| persons.get(&g(k)).cloned().unwrap_or_else(|| "(nieznana osoba)".into());
    match table {
        "trees" => format!("Drzewo „{}”", g("name")),
        "persons" => person_label(r),
        "tree_persons" => format!("{} w drzewie „{}”", p("person_id"), trees.get(&g("tree_id")).cloned().unwrap_or_default()),
        "relationships" => {
            let kind = match g("kind").as_str() {
                "ParentChild" => "rodzic → dziecko",
                "Spouse" => "małżeństwo",
                "Sibling" => "rodzeństwo",
                _ => "powiązanie",
            };
            format!("{} — {} ({kind})", p("person1_id"), p("person2_id"))
        }
        "residences" => format!("{}: miejsce {} {}", p("person_id"), g("city"), g("street")).trim().to_string(),
        "events" => format!("{}: {} {}", p("person_id"), g("kind"), g("date")).trim().to_string(),
        "media_files" => format!("{}: plik {}", p("person_id"), g("file_path").rsplit('/').next().unwrap_or("")),
        _ => r.id.clone(),
    }
}
