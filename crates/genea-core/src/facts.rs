// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Fakty z życia osoby: zdarzenia (chrzest, zgon…), uczestnicy (rodzice chrzestni, świadkowie ślubu) i źródła.
//! Odpowiada zakładce „Fakty z życia” i oknom źródeł wersji Windows (pkt 23 i 63 jej opisu).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Rodzaje zdarzeń znane programowi (w bazie mogą być też inne teksty; są zachowywane).
pub const EVENT_KINDS: [&str; 7] = ["Baptism", "Birth", "Death", "Burial", "Marriage", "School", "Other"];

/// Role uczestników. Chrzest: Godfather/Godmother/Other; ślub: Witness/Other.
pub const PARTICIPANT_ROLES: [&str; 4] = ["Godfather", "Godmother", "Witness", "Other"];

/// Rodzaje źródeł (jak w wersji Windows).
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

/// Uczestnik faktu: osoba z bazy (`person_id`) ALBO samo imię (`name`).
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
    /// Plik źródła: ścieżka względna do katalogu danych albo pełna (skany spoza niego).
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub notes: String,
    /// Osoba, od której zaczęto (opcjonalna).
    #[serde(default)]
    pub person_id: Option<Uuid>,
    /// Archiwum / zbiór.
    #[serde(default)]
    pub repository: String,
    /// Zespół, sygnatura, numer aktu.
    #[serde(default)]
    pub reference: String,
    /// Kiedy sprawdzono (wolny tekst).
    #[serde(default)]
    pub accessed_at: String,
}

fn other_kind() -> String {
    "Other".to_string()
}

/// Źródło z dopiskiem, czyja jest to osoba (do listy wyboru).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceListItem {
    #[serde(flatten)]
    pub source: SourceRecord,
    pub person_name: String,
    /// Ile faktów (zdarzeń, ślubów, miejsc) się na nie powołuje.
    pub uses: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParticipantView {
    pub role: String,
    pub person_id: Option<Uuid>,
    /// Do wyświetlenia: „Nazwisko Imię” osoby z bazy albo wpisane imię.
    pub name: String,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonRef {
    pub id: Uuid,
    pub name: String,
}

/// Jeden wiersz listy faktów. `owner` = "event" (zdarzenie) albo "marriage" (relacja małżeńska).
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
    /// Dla małżeństwa: współmałżonek.
    pub other_person: Option<PersonRef>,
    /// Czy ślub ma akt w plikach osoby (ustawiane przez aplikację po sprawdzeniu dysku).
    pub certified: bool,
}

/// Znacznik przy dacie: "" (brak), "source" (fakt ma źródło), "certificate" (jest akt w plikach).
pub type Badge = String;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FactsView {
    pub facts: Vec<FactView>,
    pub birth_badge: Badge,
    pub death_badge: Badge,
}
