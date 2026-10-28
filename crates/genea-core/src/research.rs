// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Moduł badawczy: tropy do sprawdzenia, pytania badawcze, dziennik poszukiwań, lista do przejrzenia i komentarze do osób
//! (port odpowiednich tabel wersji Windows: pkt 28, 49, 57, 69 jej opisu).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const QUESTION_STATUSES: [&str; 3] = ["Open", "Answered", "Abandoned"];
pub const LOG_OUTCOMES: [&str; 4] = ["NotFound", "Found", "Partial", "Inconclusive"];
pub const REVIEW_STATUSES: [&str; 3] = ["Open", "Done", "Ignored"];

/// „Trop do sprawdzenia”: opis i opcjonalny adres.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadRecord {
    pub id: Uuid,
    pub person_id: Uuid,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeadView {
    #[serde(flatten)]
    pub lead: LeadRecord,
    pub person_name: String,
}

/// Pytanie badawcze. „Rozstrzygnięte” wymaga wpisanego ustalenia (`answer`), inaczej za rok nie wiadomo, co ustalono.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionRecord {
    pub id: Uuid,
    pub person_id: Uuid,
    pub question: String,
    #[serde(default = "open")]
    pub status: String,
    #[serde(default)]
    pub answer: String,
    #[serde(default)]
    pub created_on: String,
    #[serde(default)]
    pub closed_on: String,
}

/// Wpis dziennika poszukiwań: GDZIE (i w jakim zakresie) szukano i z jakim wynikiem; także wyniki negatywne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogRecord {
    pub id: Uuid,
    pub person_id: Uuid,
    #[serde(default)]
    pub question_id: Option<Uuid>,
    #[serde(default)]
    pub searched_on: String,
    #[serde(default)]
    pub searched_where: String,
    #[serde(default = "not_found")]
    pub outcome: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub source_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRecord {
    pub id: Uuid,
    pub person_id: Uuid,
    /// "check" (z kontroli danych; `description` = `kod|arg|arg…` tłumaczony w interfejsie) albo własny rodzaj/tekst.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "open")]
    pub status: String,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub created_on: String,
    #[serde(default)]
    pub resolved_on: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewView {
    #[serde(flatten)]
    pub item: ReviewRecord,
    pub person_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentRecord {
    pub id: Uuid,
    pub person_id: Uuid,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub created_on: String,
    #[serde(default)]
    pub updated_on: String,
    /// Pusty = komentarz wpisany ręcznie; inaczej nazwa programu, z którego pochodzi (np. wydawca strony).
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub external_id: String,
    #[serde(default)]
    pub external_status: String,
    #[serde(default)]
    pub external_version: Option<i32>,
    #[serde(default)]
    pub remark: String,
}

fn open() -> String {
    "Open".to_string()
}
fn not_found() -> String {
    "NotFound".to_string()
}
