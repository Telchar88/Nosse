// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gender {
    Male,
    Female,
    Unknown,
}

impl Gender {
    pub fn as_str(self) -> &'static str {
        match self {
            Gender::Male => "Male",
            Gender::Female => "Female",
            Gender::Unknown => "Unknown",
        }
    }

    pub fn parse(s: &str) -> Gender {
        match s {
            "Male" => Gender::Male,
            "Female" => Gender::Female,
            _ => Gender::Unknown,
        }
    }
}

/// Relationship kind. For `ParentChild`: person 1 = parent, person 2 = child.
/// For `Spouse`: person 1 = husband, person 2 = wife.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelationKind {
    ParentChild,
    Spouse,
    Sibling,
    Other,
}

impl RelationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RelationKind::ParentChild => "ParentChild",
            RelationKind::Spouse => "Spouse",
            RelationKind::Sibling => "Sibling",
            RelationKind::Other => "Other",
        }
    }

    pub fn parse(s: &str) -> RelationKind {
        match s {
            "ParentChild" => RelationKind::ParentChild,
            "Spouse" => RelationKind::Spouse,
            "Sibling" => RelationKind::Sibling,
            _ => RelationKind::Other,
        }
    }
}

/// Who the relative being added is, relative to the person whose family we are editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Relation {
    Father,
    Mother,
    Husband,
    Wife,
    Son,
    Daughter,
}

impl Relation {
    pub fn is_parent(self) -> bool {
        matches!(self, Relation::Father | Relation::Mother)
    }
    pub fn is_child(self) -> bool {
        matches!(self, Relation::Son | Relation::Daughter)
    }
}

/// A member of a person's family. `role` is the RELATIVE's role relative to the person: "parent", "spouse" or "child".
/// Marriage data (date, place, notes) is filled in only for `spouse`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FamilyMember {
    pub relationship_id: Uuid,
    pub role: String,
    pub person: Person,
    pub date: String,
    pub place: String,
    pub notes: String,
}

/// Powody przeprowadzki (zapisywane w bazie jako tekst).
pub const MOVE_REASONS: [&str; 8] = ["Unknown", "Birth", "Marriage", "Work", "War", "Education", "Family", "Other"];

/// A person's residence; coordinates come from geocoding (may be empty).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Residence {
    pub id: Uuid,
    pub person_id: Uuid,
    pub street: String,
    pub house_number: String,
    pub flat_number: String,
    pub city: String,
    pub region: String,
    pub country: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub date_from: String,
    pub date_to: String,
    pub reason: String,
    // Fields added in 2.0.11 (columns from migration 0007); `default`, so that older JSON data still loads.
    /// The "from" / "to" year for sorting and the map (derived from the dates when they have a year).
    #[serde(default)]
    pub year_from: Option<i32>,
    #[serde(default)]
    pub year_to: Option<i32>,
    #[serde(default)]
    pub reason_details: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub source_id: Option<Uuid>,
}

/// A person's file (photo, document). `file_path` is relative to the data directory and always uses `/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaFile {
    pub id: Uuid,
    pub person_id: Uuid,
    pub file_path: String,
    pub kind: String,
    pub description: String,
    pub date: String,
    pub certificate_type: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub id: Uuid,
    pub name: String,
    /// The tree's folder name on disk (the first element of people's paths). Never empty; may differ from `name`.
    pub folder: String,
}

impl Tree {
    /// The folder derived from the tree name (for new trees and when the database has nothing).
    pub fn default_folder(name: &str) -> String {
        let f = crate::folders::sanitize(name);
        if f.is_empty() {
            "Drzewo".to_string()
        } else {
            f
        }
    }
}

/// A person. Dates are free text ("ok. 1918", "1890?"); `birth_year` is
/// a separate number for sorting and folder names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: Uuid,
    pub first_name: String,
    pub last_name: String,
    pub maiden_name: String,
    pub gender: Gender,
    pub birth_date: String,
    pub birth_year: Option<i32>,
    pub birth_place: String,
    pub birth_country: String,
    pub birth_voivodeship: String,
    pub death_date: String,
    pub death_place: String,
    pub death_country: String,
    pub death_voivodeship: String,
    pub death_cemetery: String,
    pub notes: String,
    // Addresses (street, house number, flat number). Fields added in 2.0.4; `default`, so that older JSON data still loads.
    #[serde(default)]
    pub birth_street: String,
    #[serde(default)]
    pub birth_house_number: String,
    #[serde(default)]
    pub birth_flat_number: String,
    #[serde(default)]
    pub death_street: String,
    #[serde(default)]
    pub death_house_number: String,
    #[serde(default)]
    pub death_flat_number: String,
}

impl Person {
    pub fn new(first_name: &str, last_name: &str) -> Person {
        Person {
            id: Uuid::now_v7(),
            first_name: first_name.to_string(),
            last_name: last_name.to_string(),
            maiden_name: String::new(),
            gender: Gender::Unknown,
            birth_date: String::new(),
            birth_year: None,
            birth_place: String::new(),
            birth_country: String::new(),
            birth_voivodeship: String::new(),
            death_date: String::new(),
            death_place: String::new(),
            death_country: String::new(),
            death_voivodeship: String::new(),
            death_cemetery: String::new(),
            notes: String::new(),
            birth_street: String::new(),
            birth_house_number: String::new(),
            birth_flat_number: String::new(),
            death_street: String::new(),
            death_house_number: String::new(),
            death_flat_number: String::new(),
        }
    }

    /// The SHA-256 hash of the record's content (without the identifier and timestamps).
    /// Used for comparison and synchronization.
    pub fn content_hash(&self) -> String {
        let mut h = Sha256::new();
        let year = self.birth_year.map(|y| y.to_string()).unwrap_or_default();
        for f in [
            &self.first_name,
            &self.last_name,
            &self.maiden_name,
            self.gender.as_str(),
            &self.birth_date,
            &year,
            &self.birth_place,
            &self.birth_country,
            &self.birth_voivodeship,
            &self.death_date,
            &self.death_place,
            &self.death_country,
            &self.death_voivodeship,
            &self.death_cemetery,
            &self.notes,
            &self.birth_street,
            &self.birth_house_number,
            &self.birth_flat_number,
            &self.death_street,
            &self.death_house_number,
            &self.death_flat_number,
        ] {
            h.update(f.as_bytes());
            h.update([0u8]);
        }
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_changes_with_content() {
        let mut p = Person::new("Jan", "Kowalski");
        let h1 = p.content_hash();
        p.notes = "x".into();
        assert_ne!(h1, p.content_hash());
    }

    #[test]
    fn hash_ignores_id() {
        let a = Person::new("Jan", "Kowalski");
        let b = Person::new("Jan", "Kowalski");
        assert_ne!(a.id, b.id);
        assert_eq!(a.content_hash(), b.content_hash());
    }
}
