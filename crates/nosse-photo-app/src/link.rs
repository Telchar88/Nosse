// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The connection to Nosse's database (SQLite): trees, people, face embeddings, attaching files to people's folders.
//! Nosse Foto uses the same database as Nosse (the `location.json` pointer in the `pl.nosse.app` directory); when there is no database yet,
//! it creates one in that place itself, and Nosse will use it later. Paths in the database are relative to the data directory.

use nosse_core::AppError;
use std::path::{Path, PathBuf};

use nosse_core::{extract_year, Gender, Person, Tree};
use nosse_db::Db;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const OUTSIDE_TREE: &str = "Osoby spoza rodziny";
const DB_FILE: &str = "genea.sqlite";
const NOSSE_DIR: &str = "pl.nosse.app";

pub struct Link {
    pub db: Db,
    /// The person folders; paths in the database are relative to it.
    pub data_dir: PathBuf,
    /// The database was opened by a newer version of the program (a description for the warning).
    pub newer: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct TreeDto {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Clone)]
pub struct PersonDto {
    pub id: String,
    pub label: String,
    /// "First Last" — the same format as in photo tags in Nosse
    pub tag: String,
    pub first_name: String,
    pub last_name: String,
    pub maiden_name: String,
    pub birth_year: Option<i32>,
    pub death_year: Option<i32>,
}

#[derive(Deserialize)]
pub struct NewPerson {
    pub first_name: String,
    pub last_name: String,
    #[serde(default)]
    pub maiden_name: String,
    /// "Male" | "Female" | "Unknown"
    #[serde(default)]
    pub gender: String,
    #[serde(default)]
    pub birth_year: Option<i32>,
    #[serde(default)]
    pub notes: String,
}

/// Nosse's directories `(data_dir, db_dir)`: the pointer in `<AppData>\pl.nosse.app\location.json`, otherwise that directory.
/// `data_dir` holds the person folders, `db_dir` the database, settings and backups (the same unless set separately).
pub fn nosse_dirs(foto_dir: &Path) -> (PathBuf, PathBuf) {
    nosse_db::pointer::dirs(&nosse_default_dir(foto_dir))
}

/// Nosse's fixed application directory (it holds `location.json`), next to Nosse Foto's own. The directory from before
/// the rename (`pl.genea.app`) is moved here, or used as it is when the move is not possible right now.
pub fn nosse_default_dir(foto_dir: &Path) -> PathBuf {
    let dir = foto_dir.parent().map(|p| p.join(NOSSE_DIR)).unwrap_or_else(|| foto_dir.join(NOSSE_DIR));
    nosse_db::legacy::adopt(&dir, nosse_db::legacy::OLD_APP_ID)
}

/// The places for the first-run defaults: `(Nosse's application directory, the folder that receives `Nosse/` with the
/// person files)`. Without a known Documents folder (on Linux without `xdg-user-dirs`) the files go where Nosse itself would
/// put them, into its own directory - never into Nosse Foto's, which holds only this program's state.
pub fn first_run_dirs(foto_dir: &Path, documents: Option<PathBuf>) -> (PathBuf, PathBuf) {
    let nosse_dir = nosse_default_dir(foto_dir);
    let documents = documents.unwrap_or_else(|| nosse_dir.clone());
    (nosse_dir, documents)
}

pub fn person_dto(p: &Person) -> PersonDto {
    let mut label = format!("{} {}", p.last_name, p.first_name).trim().to_string();
    let mut extra = Vec::new();
    if !p.maiden_name.is_empty() {
        extra.push(format!("z d. {}", p.maiden_name));
    }
    let by = p.birth_year.or_else(|| extract_year(&p.birth_date));
    let dy = extract_year(&p.death_date);
    match (by, dy) {
        (Some(b), Some(d)) => extra.push(format!("{b}–{d}")),
        (Some(b), None) => extra.push(format!("ur. {b}")),
        (None, Some(d)) => extra.push(format!("zm. {d}")),
        _ => {}
    }
    if !extra.is_empty() {
        label.push_str(&format!(" ({})", extra.join(", ")));
    }
    PersonDto {
        id: p.id.to_string(),
        label,
        tag: format!("{} {}", p.first_name, p.last_name).trim().to_string(),
        first_name: p.first_name.clone(),
        last_name: p.last_name.clone(),
        maiden_name: p.maiden_name.clone(),
        birth_year: by,
        death_year: dy,
    }
}

impl Link {
    pub fn open(foto_dir: &Path) -> crate::Res<Link> {
        let nosse_dir = nosse_default_dir(foto_dir);
        if let Some(file) = nosse_db::pointer::missing_database(&nosse_dir) {
            return Err(AppError::code("link.dbMissing").with("path", file.display()));
        }
        let (data_dir, db_dir) = nosse_db::pointer::dirs(&nosse_dir);
        let file = db_dir.join(DB_FILE);
        // The database shared with Nosse. When there is none yet, we create it here (the same file and schema) — Nosse will pick it up on its first start.
        for dir in [&data_dir, &db_dir] {
            std::fs::create_dir_all(dir).map_err(|e| format!("Nie można utworzyć katalogu danych ({}): {e}", dir.display()))?;
        }
        // a database from a newer version opens anyway (migrations are purely additive), but with a warning
        let own = env!("CARGO_PKG_VERSION");
        let lowered = std::env::args().any(|a| a.starts_with("--wycofano="));
        if !lowered {
            // the same backup as in Nosse, whichever program starts first after an update; a failure does not block the work
            if let Err(e) = nosse_db::backup::before_new_version(&file, own, chrono::Local::now().naive_local()) {
                eprintln!("Kopia bazy przed aktualizacją nie powiodła się: {e}");
            }
        }
        let (db, mut newer) = match Db::open(&file) {
            Ok(db) => (db, None),
            Err(nosse_db::DbError::NewerSchema(f, k)) => {
                (Db::open_with(&file, true).map_err(|e| e.to_string())?, Some(format!("schemat bazy v{f}, ta wersja zna v{k}")))
            }
            Err(e) => return Err(crate::err(e)),
        };
        nosse_db::pointer::mark_database(&nosse_dir);
        if let Some(stored) = db.record_app_version(own, lowered).map_err(|e| e.to_string())? {
            newer = Some(format!("ostatnio otwierała ją wersja {stored}, a ta to {own}"));
        }
        Ok(Link { db, data_dir, newer: if lowered { None } else { newer } })
    }

    pub fn trees(&self) -> crate::Res<Vec<TreeDto>> {
        Ok(self.db.list_trees().map_err(|e| e.to_string())?.into_iter().map(|t| TreeDto { id: t.id.to_string(), name: t.name }).collect())
    }

    pub fn persons(&self, tree_id: Uuid) -> crate::Res<Vec<PersonDto>> {
        let mut v: Vec<PersonDto> = self.db.list_persons(tree_id).map_err(|e| e.to_string())?.iter().map(person_dto).collect();
        v.sort_by_key(|a| a.label.to_lowercase());
        Ok(v)
    }

    /// The "Osoby spoza rodziny" tree (neighbors, colleagues, friends from photos) — created on first use.
    pub fn outside_tree(&self) -> crate::Res<Tree> {
        if let Some(t) = self.db.list_trees().map_err(|e| e.to_string())?.into_iter().find(|t| t.name == OUTSIDE_TREE) {
            return Ok(t);
        }
        self.db.create_tree(OUTSIDE_TREE).map_err(crate::err)
    }

    /// Creates a person in a tree: the folder (Surname/Surname_First_Year with subfolders) is created BEFORE the entry, and the path goes to the database together
    /// with the tree assignment — without this the person would be invisible in Nosse or their files would split across two directories.
    pub fn create_person(&self, np: &NewPerson, tree_id: Uuid) -> crate::Res<PersonDto> {
        if np.first_name.trim().is_empty() && np.last_name.trim().is_empty() {
            return Err(AppError::code("person.needName"));
        }
        let tree =
            self.db.list_trees().map_err(|e| e.to_string())?.into_iter().find(|t| t.id == tree_id).ok_or(AppError::code("tree.missing"))?;
        let mut p = Person::new(np.first_name.trim(), np.last_name.trim());
        p.maiden_name = np.maiden_name.trim().to_string();
        p.gender = Gender::parse(&np.gender);
        p.birth_year = np.birth_year;
        p.notes = np.notes.trim().to_string();
        let rel = self
            .db
            .create_person_folder(&self.data_dir, &tree.folder, &p.first_name, &p.last_name, p.birth_year, p.id)
            .map_err(|e| e.to_string())?;
        self.db.insert_person(&p).map_err(|e| e.to_string())?;
        self.db.add_person_to_tree(tree_id, p.id, &rel).map_err(|e| e.to_string())?;
        Ok(person_dto(&p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn podpis_osoby_z_latami_i_nazwiskiem_panienskim() {
        let mut p = Person::new("Anna", "Kowalska");
        p.maiden_name = "Nowak".into();
        p.birth_year = Some(1905);
        p.death_date = "3 maja 1980".into();
        let d = person_dto(&p);
        assert_eq!(d.label, "Kowalska Anna (z d. Nowak, 1905–1980)");
        assert_eq!(d.tag, "Anna Kowalska");
        assert_eq!(d.death_year, Some(1980));
    }

    #[test]
    fn brak_bazy_zaklada_ja_a_istniejaca_jest_wspoldzielona() {
        let tmp = tempfile::tempdir().unwrap();
        let foto = tmp.path().join("pl.nosse.foto");
        let nosse = tmp.path().join("pl.nosse.app");
        assert!(!nosse.exists());
        let l = Link::open(&foto).unwrap();
        l.db.create_tree("Rodzina").unwrap();
        drop(l);
        assert!(nosse.join("genea.sqlite").is_file());
        // the second opening sees the same
        assert_eq!(Link::open(&foto).unwrap().trees().unwrap().len(), 1);
    }

    #[test]
    fn pierwsze_uruchomienie_bez_dokumentow_kladzie_pliki_u_nosse() {
        let tmp = tempfile::tempdir().unwrap();
        let foto = tmp.path().join("pl.nosse.foto");
        let nosse = tmp.path().join("pl.nosse.app");
        let (nosse_dir, documents) = first_run_dirs(&foto, None);
        assert_eq!((&nosse_dir, &documents), (&nosse, &nosse));
        let r = nosse_db::firstrun::apply(&nosse_dir, &documents, &tmp.path().join("baza"), "Jan").unwrap();
        assert_eq!(r.data_dir, nosse.join("Nosse"));
        assert!(!foto.join("Nosse").exists());
        // a known Documents folder wins
        let docs = tmp.path().join("Dokumenty");
        assert_eq!(first_run_dirs(&foto, Some(docs.clone())), (nosse, docs));
    }

    #[test]
    fn katalogi_z_wskaznika_albo_domyslne() {
        let tmp = tempfile::tempdir().unwrap();
        let foto = tmp.path().join("pl.nosse.foto");
        let nosse = tmp.path().join("pl.nosse.app");
        std::fs::create_dir_all(&nosse).unwrap();
        assert_eq!(nosse_dirs(&foto), (nosse.clone(), nosse.clone()));
        let custom = tmp.path().join("gdzie_indziej");
        std::fs::write(nosse.join("location.json"), format!("{{\"data_dir\": {:?}}}", custom.to_string_lossy())).unwrap();
        assert_eq!(nosse_dirs(&foto), (custom.clone(), custom.clone()));
        // the database in a separate folder; the files stay where they were
        let db = tmp.path().join("baza");
        std::fs::write(
            nosse.join("location.json"),
            format!("{{\"data_dir\": {:?}, \"db_dir\": {:?}}}", custom.to_string_lossy(), db.to_string_lossy()),
        )
        .unwrap();
        assert_eq!(nosse_dirs(&foto), (custom, db.clone()));
        // the configured database folder is gone: no empty database appears in its place
        assert_eq!(Link::open(&foto).err().unwrap().code_of(), Some("link.dbMissing"));
        assert!(!db.exists());
        std::fs::create_dir_all(&db).unwrap();
        let link = Link::open(&foto).unwrap();
        assert!(db.join("genea.sqlite").is_file(), "the database is created in the database folder");
        assert!(!link.data_dir.join("genea.sqlite").exists());
        drop(link);
        // the same when only the file disappears
        std::fs::remove_file(db.join("genea.sqlite")).unwrap();
        assert_eq!(Link::open(&foto).err().unwrap().code_of(), Some("link.dbMissing"));
    }

    #[test]
    fn osoba_zalozona_w_drzewie_ma_folder_i_widac_ja_na_liscie() {
        let tmp = tempfile::tempdir().unwrap();
        let link = Link { db: Db::open_in_memory().unwrap(), data_dir: tmp.path().to_path_buf(), newer: None };
        let t = link.outside_tree().unwrap();
        assert_eq!(link.outside_tree().unwrap().id, t.id, "drzewo zakładane tylko raz");
        let d = link
            .create_person(
                &NewPerson {
                    first_name: "Józef".into(),
                    last_name: "Sąsiad".into(),
                    maiden_name: String::new(),
                    gender: "Male".into(),
                    birth_year: Some(1920),
                    notes: String::new(),
                },
                t.id,
            )
            .unwrap();
        assert_eq!(link.persons(t.id).unwrap().len(), 1);
        let rel = &link.db.person_trees(Uuid::parse_str(&d.id).unwrap()).unwrap()[0].1;
        assert!(rel.ends_with("Sąsiad_Józef_1920"), "{rel}");
        assert!(tmp.path().join(rel).join("zdjecia").is_dir());
        assert!(link
            .create_person(
                &NewPerson {
                    first_name: " ".into(),
                    last_name: "".into(),
                    maiden_name: String::new(),
                    gender: String::new(),
                    birth_year: None,
                    notes: String::new()
                },
                t.id
            )
            .is_err());
    }
}
