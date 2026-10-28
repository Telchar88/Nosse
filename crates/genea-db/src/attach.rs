// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Attaching a file to a person: a copy into their folders (one per tree) and a `media_files` record. Shared by the
//! Genea Foto and (eventually) Genea programs. Rules: the person's folder is taken from the STORED path (`tree_persons.folder_path`),
//! and computed only when it is missing — and then saved in the database right away; the same content (SHA-256) is not copied to a person twice.

use std::path::Path;

use genea_core::{files, folders, MediaFile};
use uuid::Uuid;

use crate::repo::{Db, DbError, Result};

#[derive(Debug, Clone)]
pub struct Attached {
    pub media: MediaFile,
    /// The person already had a file with this content — nothing was copied or added.
    pub already_had: bool,
}

impl Db {
    /// Whether the person has, in any of their folders, a file with the same name but different content (a collision to resolve).
    pub fn attach_conflict(&self, data_dir: &Path, person_id: Uuid, src: &Path, kind: &str) -> Result<bool> {
        let sha = files::sha256_file(src).map_err(|e| DbError::Invalid(format!("Nie można odczytać pliku: {e}")))?;
        if self.list_person_media(person_id)?.iter().any(|m| m.sha256 == sha) {
            return Ok(false);
        }
        let list: Vec<String> = self.person_trees(person_id)?.into_iter().map(|(_, r)| r).filter(|r| !r.is_empty()).collect();
        files::name_conflict(data_dir, &list, files::subfolder_for(kind), src).map_err(|e| DbError::Invalid(e.to_string()))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn attach_file(
        &self,
        data_dir: &Path,
        person_id: Uuid,
        preferred_tree: Option<Uuid>,
        src: &Path,
        kind: &str,
        description: &str,
        date: &str,
        certificate_type: &str,
    ) -> Result<Attached> {
        self.attach_file_with(data_dir, person_id, preferred_tree, src, kind, description, date, certificate_type, false)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn attach_file_with(
        &self,
        data_dir: &Path,
        person_id: Uuid,
        preferred_tree: Option<Uuid>,
        src: &Path,
        kind: &str,
        description: &str,
        date: &str,
        certificate_type: &str,
        overwrite: bool,
    ) -> Result<Attached> {
        let person = self.get_person(person_id)?.ok_or_else(|| DbError::Invalid("Nie ma takiej osoby.".into()))?;
        let sha = files::sha256_file(src).map_err(|e| DbError::Invalid(format!("Nie można odczytać pliku: {e}")))?;
        if let Some(m) = self.list_person_media(person_id)?.into_iter().find(|m| m.sha256 == sha) {
            return Ok(Attached { media: m, already_had: true });
        }
        let mut folder_list = Vec::new();
        let mut primary = 0;
        for (tree, rel) in self.person_trees(person_id)? {
            let rel = if rel.is_empty() {
                let r = folders::to_db_path(
                    &folders::create_person_folders(data_dir, &tree.folder, &person.first_name, &person.last_name, person.birth_year)
                        .map_err(|e| DbError::Invalid(format!("Nie można utworzyć folderu osoby: {e}")))?,
                );
                self.set_folder_path(tree.id, person_id, &r)?;
                r
            } else {
                rel
            };
            if Some(tree.id) == preferred_tree {
                primary = folder_list.len();
            }
            folder_list.push(rel);
        }
        if folder_list.is_empty() {
            return Err(DbError::Invalid("Osoba nie należy do żadnego drzewa.".into()));
        }
        let placed = files::place_file_with(data_dir, &folder_list, primary, files::subfolder_for(kind), src, overwrite)
            .map_err(|e| DbError::Invalid(format!("Nie można skopiować pliku: {e}")))?;
        if let Some(old) = self.list_person_media(person_id)?.into_iter().find(|m| m.file_path == placed.primary_path) {
            // the overwritten file already has a record — we update the content instead of adding a second one
            self.update_media_content(old.id, &placed.sha256, placed.size, description)?;
            let media = self.get_media(old.id)?.unwrap_or(old);
            return Ok(Attached { media, already_had: false });
        }
        let media = MediaFile {
            id: Uuid::now_v7(),
            person_id,
            file_path: placed.primary_path,
            kind: kind.into(),
            description: description.into(),
            date: date.into(),
            certificate_type: certificate_type.into(),
            sha256: placed.sha256,
            size: placed.size,
        };
        self.add_media_file(&media)?;
        Ok(Attached { media, already_had: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use genea_core::Person;

    #[test]
    fn plik_trafia_do_folderu_osoby_raz_i_zapisuje_sciezke() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("dane");
        let db = Db::open_in_memory().unwrap();
        let tree = db.create_tree("Rodzina").unwrap();
        let p = Person::new("Jan", "Nowak");
        db.insert_person(&p).unwrap();
        db.add_person_to_tree(tree.id, p.id, "").unwrap(); // the folder does not exist yet
        let src = tmp.path().join("portret.jpg");
        std::fs::write(&src, b"JPEG").unwrap();
        let a = db.attach_file(&data, p.id, Some(tree.id), &src, "Photo", "Jan; Anna", "", "None").unwrap();
        assert!(!a.already_had);
        assert!(a.media.file_path.ends_with("/zdjecia/portret.jpg"), "{}", a.media.file_path);
        assert!(data.join(&a.media.file_path).is_file());
        // the person's folder stored in the database
        assert!(!db.person_trees(p.id).unwrap()[0].1.is_empty());
        // the same file a second time: nothing new
        let b = db.attach_file(&data, p.id, Some(tree.id), &src, "Photo", "", "", "None").unwrap();
        assert!(b.already_had);
        assert_eq!(db.list_person_media(p.id).unwrap().len(), 1);
        // the same name, different content: a collision; "keep both" gives (2), "overwrite" updates the record
        std::fs::write(&src, b"JPEG-NOWY").unwrap();
        assert!(db.attach_conflict(&data, p.id, &src, "Photo").unwrap());
        let n = db.attach_file_with(&data, p.id, Some(tree.id), &src, "Photo", "nowy", "", "None", true).unwrap();
        assert!(n.media.file_path.ends_with("/zdjecia/portret.jpg"));
        let all = db.list_person_media(p.id).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].description, "nowy");
        assert_eq!(std::fs::read(data.join(&all[0].file_path)).unwrap(), b"JPEG-NOWY");
        assert!(!db.attach_conflict(&data, p.id, &src, "Photo").unwrap());
        std::fs::write(&src, b"TRZECI").unwrap();
        let k = db.attach_file(&data, p.id, Some(tree.id), &src, "Photo", "", "", "None").unwrap();
        assert!(k.media.file_path.ends_with("portret (2).jpg"), "{}", k.media.file_path);
        assert_eq!(db.list_person_media(p.id).unwrap().len(), 2);
    }
}
