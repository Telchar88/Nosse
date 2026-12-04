// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! A backup of ONE tree to a ZIP file (`dane.json` + `files/...`) and restoring it as a NEW tree.
//! Rules: scope = the tree's people + relationships whose both ends are in the tree, + their
//! events, residences, files, sources and research data; restoring remaps all identifiers
//! (nothing is overwritten), runs in a single transaction, and on error the unpacked directory is deleted.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use chrono::Utc;
use nosse_core::folders;
use nosse_db::{Db, RawRow, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zip::write::SimpleFileOptions;

use crate::pack::{safe_relative, sha256_file, Result, SyncError};

pub const TREE_FORMAT: &str = "nosse-tree";
pub const TREE_FORMAT_VERSION: u32 = 1;
const DATA: &str = "dane.json";
const FILES: &str = "pliki/";

/// Tables belonging to a person (the `person_id` column), except `tree_persons` and relationships.
const OWNED: [&str; 11] = [
    "sources",
    "residences",
    "events",
    "media_files",
    "research_leads",
    "research_questions",
    "research_log",
    "review_items",
    "person_comments",
    "photo_face_marks",
    "face_embeddings",
];

/// Columns pointing at other records (remapped; outside the backup -> NULL).
const REFS: [(&str, &[&str]); 16] = [
    ("trees", &[]),
    ("persons", &[]),
    ("tree_persons", &["tree_id", "person_id"]),
    ("sources", &["person_id"]),
    ("relationships", &["person1_id", "person2_id", "source_id"]),
    ("residences", &["person_id", "source_id"]),
    ("events", &["person_id", "source_id"]),
    ("event_participants", &["person_id", "event_id", "relationship_id"]),
    ("research_leads", &["person_id"]),
    ("research_questions", &["person_id"]),
    ("research_log", &["person_id", "question_id", "source_id"]),
    ("review_items", &["person_id"]),
    ("person_comments", &["person_id"]),
    ("photo_face_marks", &["person_id"]),
    ("face_embeddings", &["person_id"]),
    ("media_files", &["person_id"]),
];

#[derive(Serialize, Deserialize)]
struct Rec {
    id: String,
    created_at: String,
    modified_at: String,
    fields: BTreeMap<String, Option<String>>,
}

#[derive(Serialize, Deserialize)]
struct TreeData {
    format: String,
    format_version: u32,
    schema_version: u32,
    created_at: String,
    tree_name: String,
    tree_folder: String,
    /// table -> records (table order preserved in `order`)
    order: Vec<String>,
    tables: BTreeMap<String, Vec<Rec>>,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct TreeExportReport {
    pub persons: usize,
    pub relationships: usize,
    pub files: u64,
    pub bytes: u64,
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TreeImportReport {
    pub tree_id: Uuid,
    pub tree_name: String,
    pub persons: usize,
    pub files: u64,
    pub folder: String,
}

fn to_rec(r: &RawRow) -> Rec {
    Rec { id: r.id.clone(), created_at: r.created_at.clone(), modified_at: r.modified_at.clone(), fields: r.fields.clone() }
}

fn walk_files(base: &Path, rel: &Path, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(base.join(rel)) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let child = rel.join(&name);
        match e.file_type() {
            Ok(t) if t.is_dir() => walk_files(base, &child, out),
            Ok(t) if t.is_file() => out.push(child.to_string_lossy().replace('\\', "/")),
            _ => {}
        }
    }
}

/// Writes a tree backup. The target file must not exist; writing goes through `.part` and a rename.
pub fn export_tree(db: &Db, data_dir: &Path, tree_id: Uuid, out: &Path) -> Result<TreeExportReport> {
    if out.exists() {
        return Err(SyncError::Invalid("Plik docelowy już istnieje.".into()));
    }
    let tmp = out.with_extension("zip.part");
    let r = write_tree(db, data_dir, tree_id, &tmp);
    match r {
        Ok(rep) => {
            fs::rename(&tmp, out)?;
            Ok(rep)
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn write_tree(db: &Db, data_dir: &Path, tree_id: Uuid, tmp: &Path) -> Result<TreeExportReport> {
    let tid = tree_id.to_string();
    let live = |rows: Vec<RawRow>| rows.into_iter().filter(|r| r.deleted_at.is_none()).collect::<Vec<_>>();
    let tree =
        live(db.raw_rows("trees")?).into_iter().find(|r| r.id == tid).ok_or_else(|| SyncError::Invalid("Nie ma takiego drzewa.".into()))?;
    let tps: Vec<RawRow> =
        live(db.raw_rows("tree_persons")?).into_iter().filter(|r| r.fields["tree_id"].as_deref() == Some(&tid)).collect();
    let pids: HashSet<String> = tps.iter().filter_map(|r| r.fields["person_id"].clone()).collect();
    let all_persons = live(db.raw_rows("persons")?);
    let persons: Vec<RawRow> = all_persons.iter().filter(|p| pids.contains(&p.id)).cloned().collect();
    let names: HashMap<String, String> = all_persons
        .iter()
        .map(|p| {
            let f = |k: &str| p.fields.get(k).cloned().flatten().unwrap_or_default();
            (p.id.clone(), format!("{} {}", f("last_name"), f("first_name")).trim().to_string())
        })
        .collect();

    let mut tables: BTreeMap<String, Vec<RawRow>> = BTreeMap::new();
    tables.insert("trees".into(), vec![tree.clone()]);
    tables.insert("persons".into(), persons);
    tables.insert("tree_persons".into(), tps.clone());
    tables.insert(
        "relationships".into(),
        live(db.raw_rows("relationships")?)
            .into_iter()
            .filter(|r| {
                r.fields["person1_id"].as_ref().is_some_and(|p| pids.contains(p))
                    && r.fields["person2_id"].as_ref().is_some_and(|p| pids.contains(p))
            })
            .collect(),
    );
    for t in OWNED {
        let rows = live(db.raw_rows(t)?).into_iter().filter(|r| r.fields["person_id"].as_ref().is_some_and(|p| pids.contains(p))).collect();
        tables.insert(t.into(), rows);
    }
    // sources attached to events/residences/relationships/the log but belonging to people outside the tree
    let mut need: HashSet<String> = HashSet::new();
    for t in ["relationships", "residences", "events", "research_log"] {
        for r in &tables[t] {
            if let Some(Some(s)) = r.fields.get("source_id") {
                need.insert(s.clone());
            }
        }
    }
    let have: HashSet<String> = tables["sources"].iter().map(|r| r.id.clone()).collect();
    let extra: Vec<RawRow> = live(db.raw_rows("sources")?).into_iter().filter(|r| need.contains(&r.id) && !have.contains(&r.id)).collect();
    tables.get_mut("sources").unwrap().extend(extra);
    // participants of events and weddings from the backup; a person outside the tree -> just first and last name
    let ev: HashSet<String> = tables["events"].iter().map(|r| r.id.clone()).collect();
    let rl: HashSet<String> = tables["relationships"].iter().map(|r| r.id.clone()).collect();
    let mut parts: Vec<RawRow> = live(db.raw_rows("event_participants")?)
        .into_iter()
        .filter(|r| {
            r.fields["event_id"].as_ref().is_some_and(|e| ev.contains(e))
                || r.fields["relationship_id"].as_ref().is_some_and(|e| rl.contains(e))
        })
        .collect();
    for p in &mut parts {
        if let Some(Some(pid)) = p.fields.get("person_id").cloned() {
            if !pids.contains(&pid) {
                if p.fields.get("name").cloned().flatten().unwrap_or_default().is_empty() {
                    p.fields.insert("name".into(), names.get(&pid).cloned());
                }
                p.fields.insert("person_id".into(), None);
            }
        }
    }
    tables.insert("event_participants".into(), parts);

    // files: everything in the tree's person folders + registered files
    let mut paths: Vec<String> = Vec::new();
    for tp in &tps {
        let fp = tp.fields["folder_path"].clone().unwrap_or_default();
        if !fp.is_empty() {
            walk_files(data_dir, &safe_relative(&fp)?, &mut paths);
        }
    }
    let mut report =
        TreeExportReport { persons: tables["persons"].len(), relationships: tables["relationships"].len(), ..Default::default() };
    for m in &tables["media_files"] {
        if let Some(Some(p)) = m.fields.get("file_path") {
            if data_dir.join(safe_relative(p)?).is_file() {
                paths.push(p.clone());
            } else {
                report.missing.push(p.clone());
            }
        }
    }
    paths.sort();
    paths.dedup();

    let order: Vec<String> = [
        "trees",
        "persons",
        "tree_persons",
        "sources",
        "relationships",
        "residences",
        "events",
        "event_participants",
        "research_leads",
        "research_questions",
        "research_log",
        "review_items",
        "person_comments",
        "photo_face_marks",
        "face_embeddings",
        "media_files",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let data = TreeData {
        format: TREE_FORMAT.into(),
        format_version: TREE_FORMAT_VERSION,
        schema_version: SCHEMA_VERSION,
        created_at: Utc::now().to_rfc3339(),
        tree_name: tree.fields["name"].clone().unwrap_or_default(),
        tree_folder: tree.fields["folder_name"].clone().unwrap_or_default(),
        order,
        tables: tables.iter().map(|(k, v)| (k.clone(), v.iter().map(to_rec).collect())).collect(),
    };

    let mut zip = zip::ZipWriter::new(File::create(tmp)?);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file(DATA, opts)?;
    zip.write_all(&serde_json::to_vec(&data)?)?;
    for p in &paths {
        zip.start_file(format!("{FILES}{p}"), opts)?;
        let mut f = File::open(data_dir.join(safe_relative(p)?))?;
        report.bytes += io::copy(&mut f, &mut zip)?;
        report.files += 1;
    }
    zip.finish()?;
    Ok(report)
}

/// Reads the tree name from the backup (as a hint for the window), checking the format.
pub fn read_tree_name(zip_path: &Path) -> Result<String> {
    Ok(read_data(zip_path)?.tree_name)
}

fn read_data(zip_path: &Path) -> Result<TreeData> {
    let mut zip = zip::ZipArchive::new(File::open(zip_path)?)?;
    let mut s = String::new();
    zip.by_name(DATA).map_err(|_| SyncError::Invalid("To nie jest kopia drzewa (brak dane.json).".into()))?.read_to_string(&mut s)?;
    let d: TreeData = serde_json::from_str(&s)?;
    if d.format != TREE_FORMAT {
        return Err(SyncError::Invalid(format!("Nieznany format kopii: „{}”.", d.format)));
    }
    if d.format_version > TREE_FORMAT_VERSION || d.schema_version > SCHEMA_VERSION {
        return Err(SyncError::Invalid("Kopia pochodzi z nowszej wersji programu.".into()));
    }
    Ok(d)
}

fn unique_dir_name(data_dir: &Path, wanted: &str) -> String {
    let mut name = wanted.to_string();
    let mut n = 1;
    while data_dir.join(&name).exists() {
        name = format!("{wanted}_{n}");
        n += 1;
    }
    name
}

/// Restores the backup as a NEW tree (new identifiers, new directory, unique name). Nothing existing is touched.
pub fn import_tree(db: &Db, data_dir: &Path, zip_path: &Path, name_override: Option<&str>) -> Result<TreeImportReport> {
    let data = read_data(zip_path)?;
    let mut name = name_override.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&data.tree_name).to_string();
    let existing: HashSet<String> = db.list_trees()?.into_iter().map(|t| t.name).collect();
    if existing.contains(&name) {
        let base = format!("{name} (z kopii)");
        name = base.clone();
        let mut n = 2;
        while existing.contains(&name) {
            name = format!("{base} {n}");
            n += 1;
        }
    }
    let old_root = data.tree_folder.clone();
    let new_root =
        unique_dir_name(data_dir, &if old_root.is_empty() { nosse_core::model::Tree::default_folder(&name) } else { old_root.clone() });

    // remapping of all identifiers
    let mut map: HashMap<String, String> = HashMap::new();
    for recs in data.tables.values() {
        for r in recs {
            map.insert(r.id.clone(), Uuid::now_v7().to_string());
        }
    }
    let rewrite = |p: &str| -> String {
        if !old_root.is_empty() && (p == old_root || p.starts_with(&format!("{old_root}/"))) {
            format!("{new_root}{}", &p[old_root.len()..])
        } else {
            p.to_string()
        }
    };

    // 1. files
    let root_dir = data_dir.join(&new_root);
    let mut zip = zip::ZipArchive::new(File::open(zip_path)?)?;
    // files written OUTSIDE the new tree directory (a person in several trees has files in another tree's folder) — cleaned up separately on error
    let mut outside: Vec<PathBuf> = Vec::new();
    let mut hashes: HashMap<String, String> = HashMap::new();
    for r in data.tables.get("media_files").map(|v| v.as_slice()).unwrap_or(&[]) {
        if let (Some(Some(p)), Some(Some(h))) = (r.fields.get("file_path"), r.fields.get("sha256")) {
            hashes.insert(rewrite(p), h.clone());
        }
    }
    let extract = (|| -> Result<u64> {
        let mut count = 0;
        let names: Vec<String> =
            zip.file_names().filter_map(|n| n.ok()).filter(|n| n.starts_with(FILES) && !n.ends_with('/')).map(|n| n.into_owned()).collect();
        for entry_name in names {
            let rel = rewrite(&entry_name[FILES.len()..]);
            let dest = data_dir.join(safe_relative(&rel)?);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            if dest.exists() {
                return Err(SyncError::Invalid(format!("Plik już istnieje: {rel}")));
            }
            if !dest.starts_with(&root_dir) {
                outside.push(dest.clone());
            }
            io::copy(&mut zip.by_name(&entry_name)?, &mut File::create(&dest)?)?;
            if let Some(h) = hashes.get(&rel) {
                if !h.is_empty() && sha256_file(&dest)? != *h {
                    return Err(SyncError::Invalid(format!("Uszkodzony plik w kopii (zły skrót): {rel}")));
                }
            }
            count += 1;
        }
        Ok(count)
    })();
    let files = match extract {
        Ok(n) => n,
        Err(e) => {
            let _ = fs::remove_dir_all(&root_dir);
            outside.iter().for_each(|f| drop(fs::remove_file(f)));
            return Err(e);
        }
    };

    // 2. the database, in a single transaction
    let new_tree_id = map[&data.tables["trees"][0].id].clone();
    let written = db.with_transaction(|db| {
        let mut persons = 0;
        for table in &data.order {
            let refs = REFS.iter().find(|(t, _)| t == table).map(|(_, c)| *c).unwrap_or(&[]);
            for r in data.tables.get(table).map(|v| v.as_slice()).unwrap_or(&[]) {
                let mut fields = r.fields.clone();
                for c in refs {
                    if let Some(Some(v)) = fields.get(*c).cloned() {
                        fields.insert((*c).to_string(), map.get(&v).cloned());
                    }
                }
                match table.as_str() {
                    "trees" => {
                        fields.insert("name".into(), Some(name.clone()));
                        fields.insert("folder_name".into(), Some(new_root.clone()));
                    }
                    "tree_persons" | "media_files" | "sources" => {
                        let col = if table == "tree_persons" { "folder_path" } else { "file_path" };
                        if let Some(Some(p)) = fields.get(col).cloned() {
                            fields.insert(col.into(), Some(rewrite(&p)));
                        }
                    }
                    "persons" => persons += 1,
                    _ => {}
                }
                let row = RawRow {
                    id: map[&r.id].clone(),
                    created_at: r.created_at.clone(),
                    modified_at: r.modified_at.clone(),
                    deleted_at: None,
                    fields,
                };
                db.raw_upsert(table, &row)?;
            }
        }
        Ok(persons)
    });
    match written {
        Ok(persons) => {
            // empty person subfolders (as when creating a person)
            for tp in data.tables.get("tree_persons").map(|v| v.as_slice()).unwrap_or(&[]) {
                if let Some(Some(p)) = tp.fields.get("folder_path") {
                    if !p.is_empty() {
                        if let Ok(rel) = safe_relative(&rewrite(p)) {
                            for sub in folders::SUBFOLDERS {
                                let _ = fs::create_dir_all(data_dir.join(&rel).join(sub));
                            }
                        }
                    }
                }
            }
            Ok(TreeImportReport {
                tree_id: Uuid::parse_str(&new_tree_id).map_err(|e| SyncError::Invalid(e.to_string()))?,
                tree_name: name,
                persons,
                files,
                folder: new_root,
            })
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&root_dir);
            outside.iter().for_each(|f| drop(fs::remove_file(f)));
            Err(e.into())
        }
    }
}
