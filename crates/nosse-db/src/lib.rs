// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Nosse's SQLite database: migrations and operations on trees, people and relationships.

mod attach;
pub mod backup;
mod consistency;
mod coverage;
mod duplicates;
mod facestore;
mod facts;
mod filecheck;
pub mod firstrun;
pub mod legacy;
mod listing;
mod mediascan;
mod merge_person;
mod migrate;
mod personfolder;
mod places;
pub mod pointer;
mod rawsync;
mod repair;
mod repo;
mod research;
mod scanbooks;

pub use attach::Attached;
pub use consistency::Issue as ConsistencyIssue;
pub use coverage::AncestorRow;
pub use duplicates::{DupGroup, DupPerson};
pub use facestore::{vector_from_b64, vector_to_b64, FaceEmbedding};
pub use listing::{ParentNames, RelRow};
pub use mediascan::FoundFile;
pub use merge_person::MergeReport;
pub use migrate::SCHEMA_VERSION;
pub use places::{place_key, PlaceRow};
pub use rawsync::{canonical_hash, serde_json_snapshot, RawRow, TABLES};
pub use repo::{Db, DbError, MediaStats};
pub use scanbooks::{list_scan_files, natural_cmp, suggest_book_name, BookSummary, BookView, BookmarkRecord};
