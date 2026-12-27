// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! A scan of a tree's person folders: files in `zdjecia`/`dokumenty`/`inne` that have no record in `media_files`.
//! Reason: the photo program copies a file into a person's folder without registering it, and files get dropped in by hand. The file kind
//! is recognized by the SUBFOLDER name (Nosse Foto creates the same names). Known paths are computed for the WHOLE database, not just the tree.

use std::collections::HashSet;
use std::path::Path;

use nosse_core::{files, folders, MediaFile};
use serde::Serialize;
use uuid::Uuid;

use crate::repo::{Db, Result};

#[derive(Debug, Clone, Serialize)]
pub struct FoundFile {
    pub person_id: Uuid,
    pub person: String,
    /// a relative path (with `/`) in the data directory
    pub rel_path: String,
    pub file_name: String,
    /// "Photo" | "Document" | "Other"
    pub kind: &'static str,
}

const BUCKETS: [(&str, &str); 3] = [("zdjecia", "Photo"), ("dokumenty", "Document"), ("inne", "Other")];

impl Db {
    pub fn find_unregistered(&self, tree_id: Uuid, data_dir: &Path) -> Result<Vec<FoundFile>> {
        let known: files::KnownPaths = self.list_media_files()?.into_iter().map(|m| m.file_path).collect();
        let mut st = self.conn.prepare(
            "SELECT p.id, p.first_name, p.last_name, tp.folder_path
               FROM tree_persons tp JOIN persons p ON p.id = tp.person_id
              WHERE tp.tree_id = ?1 AND tp.deleted_at IS NULL AND p.deleted_at IS NULL AND tp.folder_path <> ''
              ORDER BY p.last_name, p.first_name",
        )?;
        let rows: Vec<(String, String, String, String)> = st
            .query_map([tree_id.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<std::result::Result<_, _>>()?;
        // a folder shared by several people (identical data) — it is unknown whose file it is, so we skip it
        let mut users: std::collections::HashMap<String, HashSet<String>> = std::collections::HashMap::new();
        for (id, _, _, folder) in &rows {
            users.entry(folder.trim_end_matches('/').to_lowercase()).or_default().insert(id.clone());
        }
        let mut found = Vec::new();
        for (id, first, last, folder) in rows {
            let folder = folder.trim_end_matches('/').to_string();
            if users.get(&folder.to_lowercase()).is_some_and(|u| u.len() > 1) || !data_dir.join(&folder).is_dir() {
                continue;
            }
            for (sub, kind) in BUCKETS {
                let Ok(rd) = std::fs::read_dir(data_dir.join(&folder).join(sub)) else { continue };
                let mut names: Vec<String> = rd
                    .flatten()
                    .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect();
                names.sort();
                for name in names {
                    let rel = folders::to_db_path(&Path::new(&folder).join(sub).join(&name));
                    if known.contains(data_dir, &rel) {
                        continue;
                    }
                    found.push(FoundFile {
                        person_id: Uuid::parse_str(&id).unwrap_or_default(),
                        person: format!("{last} {first}").trim().to_string(),
                        rel_path: rel,
                        file_name: name,
                        kind,
                    });
                }
            }
        }
        Ok(found)
    }

    /// Adds the files found. The description (e.g. EXIF tags) is supplied by `describe`. Returns (added, with a description).
    pub fn register_found(&self, data_dir: &Path, found: &[FoundFile], describe: impl Fn(&Path) -> String) -> Result<(usize, usize)> {
        let mut known: files::KnownPaths = self.list_media_files()?.into_iter().map(|m| m.file_path).collect();
        let (mut added, mut with_desc) = (0, 0);
        self.with_transaction(|db| {
            for f in found {
                if known.contains(data_dir, &f.rel_path) {
                    continue; // already registered (a stale list or the same path twice)
                }
                known.insert(&f.rel_path);
                let abs = data_dir.join(&f.rel_path);
                let Ok(sha) = files::sha256_file(&abs) else { continue };
                let size = std::fs::metadata(&abs).map(|m| m.len()).unwrap_or(0);
                let description = describe(&abs);
                if !description.is_empty() {
                    with_desc += 1;
                }
                db.add_media_file(&MediaFile {
                    id: Uuid::now_v7(),
                    person_id: f.person_id,
                    file_path: f.rel_path.clone(),
                    kind: f.kind.into(),
                    description,
                    date: String::new(),
                    certificate_type: "None".into(),
                    sha256: sha,
                    size,
                })?;
                added += 1;
            }
            Ok(())
        })?;
        Ok((added, with_desc))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nosse_core::Person;

    #[test]
    fn znajduje_i_rejestruje_tylko_nowe_pliki_z_rodzajem_po_podkatalogu() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        let db = Db::open_in_memory().unwrap();
        let tree = db.create_tree("Rodzina").unwrap();
        let p = Person::new("Jan", "Nowak");
        db.insert_person(&p).unwrap();
        let rel = folders::to_db_path(&folders::create_person_folders(data, &tree.folder, "Jan", "Nowak", Some(1900)).unwrap());
        db.add_person_to_tree(tree.id, p.id, &rel).unwrap();
        std::fs::write(data.join(&rel).join("zdjecia/a.jpg"), b"A").unwrap();
        std::fs::write(data.join(&rel).join("dokumenty/akt.pdf"), b"B").unwrap();
        std::fs::write(data.join(&rel).join("inne/x.bin"), b"C").unwrap();
        // one already registered (letter case in the path does not matter)
        db.add_media_file(&MediaFile {
            id: Uuid::now_v7(),
            person_id: p.id,
            file_path: format!("{rel}/zdjecia/A.JPG"),
            kind: "Photo".into(),
            description: String::new(),
            date: String::new(),
            certificate_type: "None".into(),
            sha256: "x".into(),
            size: 1,
        })
        .unwrap();
        let found = db.find_unregistered(tree.id, data).unwrap();
        assert_eq!(
            found.iter().map(|f| (f.file_name.as_str(), f.kind)).collect::<Vec<_>>(),
            vec![("akt.pdf", "Document"), ("x.bin", "Other")]
        );
        let (added, with) = db
            .register_found(data, &found, |p| if p.extension().is_some_and(|e| e == "pdf") { "opis".into() } else { String::new() })
            .unwrap();
        assert_eq!((added, with), (2, 1));
        assert!(db.find_unregistered(tree.id, data).unwrap().is_empty());
        let media = db.list_person_media(p.id).unwrap();
        assert_eq!(media.len(), 3);
        assert!(media.iter().any(|m| m.kind == "Document" && m.description == "opis" && m.size == 1));

        // On Linux names differing only in letter case are separate files: with both on the disk, `a.jpg` is a new one.
        if cfg!(target_os = "linux") {
            std::fs::write(data.join(&rel).join("zdjecia/A.JPG"), b"D").unwrap();
            let unregistered =
                || db.file_check(tree.id, data).unwrap().into_iter().filter(|i| i.code == "file_unregistered").map(|i| i.args[0].clone());
            assert_eq!(unregistered().collect::<Vec<_>>(), vec![format!("{rel}/zdjecia/a.jpg")]);
            let found = db.find_unregistered(tree.id, data).unwrap();
            assert_eq!(found.iter().map(|f| f.file_name.as_str()).collect::<Vec<_>>(), vec!["a.jpg"]);
            assert_eq!(db.register_found(data, &found, |_| String::new()).unwrap().0, 1);
            assert!(db.find_unregistered(tree.id, data).unwrap().is_empty());
        }
    }
}
