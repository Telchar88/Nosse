// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The check of a tree's files and folders (READ-ONLY; repairs and moves nothing). A drift between `folder_path` and
//! where files are written was a SILENT bug, and this check turns that class of problems
//! into a list. It checks: a file missing on disk, a file outside its person's folder, a missing person folder,
//! a folder name out of date relative to the person's data (cosmetic), and files in a person's folder with no database record.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use genea_core::folders;
use uuid::Uuid;

use crate::consistency::Issue;
use crate::repo::{uuid_of, Db, Result};

impl Db {
    pub fn file_check(&self, tree_id: Uuid, data_dir: &Path) -> Result<Vec<Issue>> {
        let tree = self.list_trees()?.into_iter().find(|t| t.id == tree_id);
        let tree_folder = tree.map(|t| t.folder).unwrap_or_default();

        // The tree's people and their folders (in all trees, for checking "outside the person's folder").
        let mut st = self.conn.prepare(
            "SELECT p.id, p.first_name, p.last_name, p.birth_year, tp.folder_path, tp.tree_id
               FROM persons p JOIN tree_persons tp ON tp.person_id = p.id AND tp.deleted_at IS NULL
              WHERE p.deleted_at IS NULL AND p.id IN (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)",
        )?;
        struct Row {
            id: Uuid,
            name: String,
            first: String,
            last: String,
            year: Option<i32>,
            folder: String,
            in_this_tree: bool,
        }
        let rows: Vec<Row> = st
            .query_map([tree_id.to_string()], |r| {
                let (first, last): (String, String) = (r.get(1)?, r.get(2)?);
                Ok(Row {
                    id: uuid_of(r.get(0)?),
                    name: format!("{last} {first}").trim().to_string(),
                    first,
                    last,
                    year: r.get(3)?,
                    folder: r.get(4)?,
                    in_this_tree: r.get::<_, String>(5)? == tree_id.to_string(),
                })
            })?
            .collect::<std::result::Result<_, _>>()?;

        let mut folders_of: HashMap<Uuid, Vec<String>> = HashMap::new();
        let mut names: HashMap<Uuid, String> = HashMap::new();
        for r in &rows {
            names.insert(r.id, r.name.clone());
            if !r.folder.is_empty() {
                folders_of.entry(r.id).or_default().push(r.folder.to_lowercase());
            }
        }

        let mut issues: Vec<Issue> = Vec::new();
        let mut push = |id: Uuid, code: &'static str, severity: &'static str, args: Vec<String>| {
            issues.push(Issue { person_id: id, person_name: names.get(&id).cloned().unwrap_or_default(), code, severity, args });
        };

        // Files registered in the database (the whole database: the same file can be attached to people from different trees).
        let mut registered: HashSet<String> = HashSet::new();
        let mut st = self.conn.prepare("SELECT person_id, file_path FROM media_files WHERE deleted_at IS NULL")?;
        let media: Vec<(Uuid, String)> =
            st.query_map([], |r| Ok((uuid_of(r.get(0)?), r.get::<_, String>(1)?)))?.collect::<std::result::Result<_, _>>()?;
        for (_, path) in &media {
            registered.insert(path.to_lowercase());
        }
        for (person, path) in &media {
            if !names.contains_key(person) {
                continue; // a file of a person outside this tree
            }
            if !data_dir.join(path).is_file() {
                push(*person, "file_missing", "error", vec![path.clone()]);
                continue;
            }
            if let Some(folders) = folders_of.get(person) {
                let low = path.to_lowercase();
                if !folders.iter().any(|f| low.starts_with(&format!("{f}/"))) {
                    push(*person, "file_outside_folder", "warning", vec![path.clone(), folders[0].clone()]);
                }
            }
        }

        // The folders of this tree's people.
        for r in rows.iter().filter(|r| r.in_this_tree && !r.folder.is_empty()) {
            let dir = data_dir.join(&r.folder);
            if !dir.is_dir() {
                push(r.id, "folder_missing", "error", vec![r.folder.clone()]);
                continue;
            }
            let expected = format!("{}/{}", tree_folder, folders::to_db_path(&folders::person_relative_path(&r.first, &r.last, r.year)));
            if !r.folder.eq_ignore_ascii_case(&expected) && r.folder.to_lowercase() != expected.to_lowercase() {
                push(r.id, "folder_name_stale", "info", vec![r.folder.clone(), expected]);
            }
            for sub in folders::SUBFOLDERS {
                let Ok(rd) = std::fs::read_dir(dir.join(sub)) else { continue };
                for e in rd.flatten().filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false)) {
                    let rel = format!("{}/{}/{}", r.folder, sub, e.file_name().to_string_lossy());
                    if !registered.contains(&rel.to_lowercase()) {
                        push(r.id, "file_unregistered", "info", vec![rel]);
                    }
                }
            }
        }
        let rank = |s: &str| match s {
            "error" => 0,
            "warning" => 1,
            _ => 2,
        };
        issues.sort_by(|a, b| {
            rank(a.severity).cmp(&rank(b.severity)).then_with(|| a.person_name.cmp(&b.person_name)).then_with(|| a.code.cmp(b.code))
        });
        Ok(issues)
    }
}
