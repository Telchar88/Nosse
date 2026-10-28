// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Połączenie z bazą Genei (SQLite): drzewa, osoby, odciski twarzy, dołączanie plików do folderów osób.
//! Genea Foto korzysta z tej samej bazy co Genea (wskaźnik `location.json` w katalogu `pl.genea.app`); gdy bazy jeszcze nie ma,
//! zakłada ją sama w tym miejscu, a Genea użyje jej później. Ścieżki w bazie są względne względem katalogu danych.

use std::path::{Path, PathBuf};

use genea_core::{extract_year, folders, Gender, Person, Tree};
use genea_db::Db;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const OUTSIDE_TREE: &str = "Osoby spoza rodziny";
const DB_FILE: &str = "genea.sqlite";
const GENEA_DIR: &str = "pl.genea.app";

pub struct Link {
    pub db: Db,
    pub data_dir: PathBuf,
    /// Baza była otwierana nowszą wersją programu (opis do ostrzeżenia).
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
    /// „Imię Nazwisko” — taki sam zapis jak w tagach zdjęć w Genei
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

/// Katalog danych Genei: wskaźnik w `<AppData>\pl.genea.app\location.json`, inaczej ten katalog.
pub fn genea_data_dir(foto_dir: &Path) -> PathBuf {
    let default_dir = foto_dir.parent().map(|p| p.join(GENEA_DIR)).unwrap_or_else(|| foto_dir.join(GENEA_DIR));
    std::fs::read_to_string(default_dir.join("location.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["data_dir"].as_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or(default_dir)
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
    pub fn open(foto_dir: &Path) -> Result<Link, String> {
        let data_dir = genea_data_dir(foto_dir);
        let file = data_dir.join(DB_FILE);
        // Baza współdzielona z Geneą. Gdy jej jeszcze nie ma, zakładamy ją tu (ten sam plik i schemat) — Genea podchwyci ją przy pierwszym starcie.
        std::fs::create_dir_all(&data_dir).map_err(|e| format!("Nie można utworzyć katalogu danych ({}): {e}", data_dir.display()))?;
        // baza z nowszej wersji otwiera się mimo to (migracje są wyłącznie dokładające), ale z ostrzeżeniem
        let own = env!("CARGO_PKG_VERSION");
        let (db, mut newer) = match Db::open(&file) {
            Ok(db) => (db, None),
            Err(genea_db::DbError::NewerSchema(f, k)) => {
                (Db::open_with(&file, true).map_err(|e| e.to_string())?, Some(format!("schemat bazy v{f}, ta wersja zna v{k}")))
            }
            Err(e) => return Err(e.to_string()),
        };
        let lowered = std::env::args().any(|a| a.starts_with("--wycofano="));
        if let Some(stored) = db.record_app_version(own, lowered).map_err(|e| e.to_string())? {
            newer = Some(format!("ostatnio otwierała ją wersja {stored}, a ta to {own}"));
        }
        Ok(Link { db, data_dir, newer: if lowered { None } else { newer } })
    }

    pub fn trees(&self) -> Result<Vec<TreeDto>, String> {
        Ok(self.db.list_trees().map_err(|e| e.to_string())?.into_iter().map(|t| TreeDto { id: t.id.to_string(), name: t.name }).collect())
    }

    pub fn persons(&self, tree_id: Uuid) -> Result<Vec<PersonDto>, String> {
        let mut v: Vec<PersonDto> = self.db.list_persons(tree_id).map_err(|e| e.to_string())?.iter().map(person_dto).collect();
        v.sort_by_key(|a| a.label.to_lowercase());
        Ok(v)
    }

    /// Drzewo „Osoby spoza rodziny” (sąsiedzi, koledzy, znajomi ze zdjęć) — zakładane przy pierwszym użyciu.
    pub fn outside_tree(&self) -> Result<Tree, String> {
        if let Some(t) = self.db.list_trees().map_err(|e| e.to_string())?.into_iter().find(|t| t.name == OUTSIDE_TREE) {
            return Ok(t);
        }
        self.db.create_tree(OUTSIDE_TREE).map_err(|e| e.to_string())
    }

    /// Zakłada osobę w drzewie: folder (Nazwisko/Nazwisko_Imię_Rok z podfolderami) powstaje PRZED wpisem, a ścieżka trafia do bazy razem
    /// z przypisaniem do drzewa — bez tego osoba byłaby w Genei niewidoczna albo jej pliki rozjechałyby się na dwa katalogi.
    pub fn create_person(&self, np: &NewPerson, tree_id: Uuid) -> Result<PersonDto, String> {
        if np.first_name.trim().is_empty() && np.last_name.trim().is_empty() {
            return Err("Podaj imię lub nazwisko.".into());
        }
        let tree =
            self.db.list_trees().map_err(|e| e.to_string())?.into_iter().find(|t| t.id == tree_id).ok_or("Nie ma takiego drzewa.")?;
        let mut p = Person::new(np.first_name.trim(), np.last_name.trim());
        p.maiden_name = np.maiden_name.trim().to_string();
        p.gender = Gender::parse(&np.gender);
        p.birth_year = np.birth_year;
        p.notes = np.notes.trim().to_string();
        let rel = folders::to_db_path(
            &folders::create_person_folders(&self.data_dir, &tree.folder, &p.first_name, &p.last_name, p.birth_year)
                .map_err(|e| format!("Nie można utworzyć folderu osoby: {e}"))?,
        );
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
        let foto = tmp.path().join("pl.genea.foto");
        let genea = tmp.path().join("pl.genea.app");
        assert!(!genea.exists());
        let l = Link::open(&foto).unwrap();
        l.db.create_tree("Rodzina").unwrap();
        drop(l);
        assert!(genea.join("genea.sqlite").is_file());
        // drugie otwarcie widzi to samo
        assert_eq!(Link::open(&foto).unwrap().trees().unwrap().len(), 1);
    }

    #[test]
    fn katalog_danych_z_wskaznika_albo_domyslny() {
        let tmp = tempfile::tempdir().unwrap();
        let foto = tmp.path().join("pl.genea.foto");
        let genea = tmp.path().join("pl.genea.app");
        std::fs::create_dir_all(&genea).unwrap();
        assert_eq!(genea_data_dir(&foto), genea);
        let custom = tmp.path().join("gdzie_indziej");
        std::fs::write(genea.join("location.json"), format!("{{\"data_dir\": {:?}}}", custom.to_string_lossy())).unwrap();
        assert_eq!(genea_data_dir(&foto), custom);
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
