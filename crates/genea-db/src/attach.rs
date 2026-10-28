// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Dołączanie pliku do osoby: kopia do jej folderów (po jednym w każdym drzewie) i rekord `media_files`. Wspólne dla programów
//! Genea Foto i (docelowo) Genea. Zasady z wersji Windows (pkt 53): folder osoby bierzemy z ZAPISANEJ ścieżki (`tree_persons.folder_path`),
//! a wyliczamy go dopiero, gdy go brak — i wtedy od razu zapisujemy w bazie; ta sama treść (SHA-256) u osoby nie jest kopiowana drugi raz.

use std::path::Path;

use genea_core::{files, folders, MediaFile};
use uuid::Uuid;

use crate::repo::{Db, DbError, Result};

#[derive(Debug, Clone)]
pub struct Attached {
    pub media: MediaFile,
    /// Osoba miała już plik o tej treści — nic nie skopiowano ani nie dopisano.
    pub already_had: bool,
}

impl Db {
    /// Czy osoba ma w którymś ze swoich folderów plik o tej samej nazwie, ale innej treści (kolizja do rozstrzygnięcia).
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
            // nadpisany plik ma już rekord — aktualizujemy treść, zamiast dopisywać drugi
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
        db.add_person_to_tree(tree.id, p.id, "").unwrap(); // folder jeszcze nie istnieje
        let src = tmp.path().join("portret.jpg");
        std::fs::write(&src, b"JPEG").unwrap();
        let a = db.attach_file(&data, p.id, Some(tree.id), &src, "Photo", "Jan; Anna", "", "None").unwrap();
        assert!(!a.already_had);
        assert!(a.media.file_path.ends_with("/zdjecia/portret.jpg"), "{}", a.media.file_path);
        assert!(data.join(&a.media.file_path).is_file());
        // folder osoby zapisany w bazie
        assert!(!db.person_trees(p.id).unwrap()[0].1.is_empty());
        // ten sam plik drugi raz: nic nowego
        let b = db.attach_file(&data, p.id, Some(tree.id), &src, "Photo", "", "", "None").unwrap();
        assert!(b.already_had);
        assert_eq!(db.list_person_media(p.id).unwrap().len(), 1);
        // ta sama nazwa, inna treść: kolizja; „zachowaj oba” daje (2), „nadpisz” aktualizuje rekord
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
