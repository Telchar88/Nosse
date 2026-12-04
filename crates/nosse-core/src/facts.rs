// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Facts from a person's life: events (baptism, death…), participants (godparents, wedding witnesses) and sources.
//! Corresponds to the "Life facts" tab and the source dialogs.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Event kinds known to the program (the database may hold other texts too; they are preserved).
pub const EVENT_KINDS: [&str; 7] = ["Baptism", "Birth", "Death", "Burial", "Marriage", "School", "Other"];

/// Participant roles. Baptism: Godfather/Godmother/Other; wedding: Witness/Other.
pub const PARTICIPANT_ROLES: [&str; 4] = ["Godfather", "Godmother", "Witness", "Other"];

/// Source kinds.
pub const SOURCE_KINDS: [&str; 4] = ["Document", "Website", "OralRelation", "Other"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRecord {
    pub id: Uuid,
    pub person_id: Uuid,
    pub kind: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub place: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub source_id: Option<Uuid>,
}

/// A fact's participant: a person from the database (`person_id`) OR just a name (`name`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParticipantRecord {
    #[serde(default)]
    pub id: Option<Uuid>,
    pub role: String,
    #[serde(default)]
    pub person_id: Option<Uuid>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRecord {
    pub id: Uuid,
    pub name: String,
    #[serde(default = "other_kind")]
    pub kind: String,
    /// The source file: a path relative to the data directory or a full one (scans from outside it).
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub notes: String,
    /// The person we started from (optional).
    #[serde(default)]
    pub person_id: Option<Uuid>,
    /// Archive / collection.
    #[serde(default)]
    pub repository: String,
    /// Fonds, call number, record number.
    #[serde(default)]
    pub reference: String,
    /// Kiedy sprawdzono (wolny tekst).
    #[serde(default)]
    pub accessed_at: String,
}

fn other_kind() -> String {
    "Other".to_string()
}

/// A source with a note of whose person it is (for the picker list).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceListItem {
    #[serde(flatten)]
    pub source: SourceRecord,
    pub person_name: String,
    /// How many facts (events, weddings, residences) cite it.
    pub uses: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParticipantView {
    pub role: String,
    pub person_id: Option<Uuid>,
    /// For display: "Surname First name" of a person from the database, or the typed name.
    pub name: String,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonRef {
    pub id: Uuid,
    pub name: String,
}

/// One row of the facts list. `owner` = "event" (an event) or "marriage" (a spouse relationship).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FactView {
    pub owner: String,
    pub id: Uuid,
    pub kind: String,
    pub date: String,
    pub place: String,
    pub notes: String,
    pub source_id: Option<Uuid>,
    pub source_name: String,
    pub participants: Vec<ParticipantView>,
    /// For a marriage: the spouse.
    pub other_person: Option<PersonRef>,
    /// Whether the wedding has a record among the person's files (set by the application after checking the disk).
    pub certified: bool,
}

/// The marker next to a date: "" (none), "source" (the fact has a source), "certificate" (a record exists among the files).
pub type Badge = String;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FactsView {
    pub facts: Vec<FactView>,
    pub birth_badge: Badge,
    pub death_badge: Badge,
}
