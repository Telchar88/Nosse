// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The research module: leads to check, research questions, the search log, the review list and comments on people
//! (the corresponding tables of the earlier Windows version).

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

/// A research question. "Answered" requires a recorded finding (`answer`), otherwise a year later nobody knows what was established.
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

/// A search log entry: WHERE (and in what scope) we looked and with what result; negative results too.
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
    /// "check" (from the data check; `description` = `code|arg|arg…` translated in the UI) or a custom kind/text.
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
    /// Empty = a comment typed by hand; otherwise the name of the program it comes from (e.g. a website publisher).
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
