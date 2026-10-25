//! Baza SQLite Genei: migracje i operacje na drzewach, osobach i relacjach.

pub mod backup;
mod attach;
mod consistency;
mod coverage;
mod duplicates;
mod filecheck;
mod facestore;
mod facts;
mod listing;
mod mediascan;
mod merge_person;
mod places;
mod repair;
mod scanbooks;
mod research;
mod migrate;
mod rawsync;
mod repo;

pub use migrate::SCHEMA_VERSION;
pub use rawsync::{canonical_hash, serde_json_snapshot, RawRow, TABLES};
pub use consistency::Issue as ConsistencyIssue;
pub use coverage::AncestorRow;
pub use duplicates::{DupGroup, DupPerson};
pub use attach::Attached;
pub use facestore::{vector_from_b64, vector_to_b64, FaceEmbedding};
pub use mediascan::FoundFile;
pub use listing::{ParentNames, RelRow};
pub use merge_person::MergeReport;
pub use scanbooks::{list_scan_files, natural_cmp, suggest_book_name, BookSummary, BookView, BookmarkRecord};
pub use places::{place_key, PlaceRow};
pub use repo::{Db, DbError, MediaStats};
