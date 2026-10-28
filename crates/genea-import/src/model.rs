// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use genea_core::{extract_year, Gender, Person};

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("błąd pliku: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Db(#[from] genea_db::DbError),
}

/// A residence from an import (without coordinates; geocoding happens later in the person window).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportedResidence {
    pub street: String,
    pub city: String,
    pub region: String,
    pub country: String,
    pub date: String,
    /// "Birth" for a birth place turned into the first residence, otherwise "Unknown".
    pub reason: String,
}

/// A person from a file. Surnames are already resolved (see `gedcom::resolve_surnames`):
/// the preview and the save read the same fields, so they cannot drift apart.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportedPerson {
    /// The identifier in the file (GEDCOM: "I12"); empty for Excel.
    pub source_id: String,
    pub first_name: String,
    pub last_name: String,
    pub maiden_name: String,
    pub gender: Option<bool>, // Some(true)=male, Some(false)=female
    pub birth_date: String,
    pub birth_place: String,
    pub birth_country: String,
    pub birth_voivodeship: String,
    pub death_date: String,
    pub death_place: String,
    pub death_country: String,
    pub death_voivodeship: String,
    pub cemetery: String,
    pub occupation: String,
    pub notes: Vec<String>,
    pub residences: Vec<ImportedResidence>,
}

impl ImportedPerson {
    pub fn display_name(&self) -> String {
        format!("{} {}", self.last_name, self.first_name).trim().to_string()
    }

    /// Whether the person is fit to be saved at all (has a first name or a surname).
    pub fn is_usable(&self) -> bool {
        !self.first_name.trim().is_empty() || !self.last_name.trim().is_empty()
    }

    /// The birth place becomes the first residence (reason: Birth).
    pub fn add_birth_residence(&mut self) {
        if !self.birth_place.is_empty() {
            self.residences.insert(
                0,
                ImportedResidence {
                    city: self.birth_place.clone(),
                    region: self.birth_voivodeship.clone(),
                    country: self.birth_country.clone(),
                    date: self.birth_date.clone(),
                    reason: "Birth".into(),
                    ..Default::default()
                },
            );
        }
    }

    pub fn birth_year(&self) -> Option<i32> {
        extract_year(&self.birth_date)
    }

    pub fn to_person(&self) -> Person {
        let mut p = Person::new(&self.first_name, &self.last_name);
        p.maiden_name = self.maiden_name.clone();
        p.gender = match self.gender {
            Some(true) => Gender::Male,
            Some(false) => Gender::Female,
            None => Gender::Unknown,
        };
        p.birth_date = self.birth_date.clone();
        p.birth_year = self.birth_year();
        p.birth_place = self.birth_place.clone();
        p.birth_country = self.birth_country.clone();
        p.birth_voivodeship = self.birth_voivodeship.clone();
        p.death_date = self.death_date.clone();
        p.death_place = self.death_place.clone();
        p.death_country = self.death_country.clone();
        p.death_voivodeship = self.death_voivodeship.clone();
        p.death_cemetery = self.cemetery.clone();
        let mut notes: Vec<String> = Vec::new();
        if !self.occupation.is_empty() {
            notes.push(format!("Zawód: {}", self.occupation));
        }
        notes.extend(self.notes.iter().filter(|n| !n.trim().is_empty()).cloned());
        p.notes = notes.join("\n");
        p
    }
}

/// Rodzina z GEDCOM (`0 @F1@ FAM`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportedFamily {
    pub husband: Option<String>,
    pub wife: Option<String>,
    pub children: Vec<String>,
    pub marriage_date: String,
    pub marriage_place: String,
}

#[derive(Debug, Clone, Default)]
pub struct ImportSource {
    pub persons: Vec<ImportedPerson>,
    pub families: Vec<ImportedFamily>,
    /// Notes from reading (skipped records, incomprehensible dates etc.).
    pub warnings: Vec<String>,
}
