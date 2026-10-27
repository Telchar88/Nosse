//! Model danych i logika domenowa Genei (bez GUI i bez bazy).

pub mod facts;
pub mod files;
pub mod folders;
pub mod model;
pub mod research;
pub mod services;

pub use folders::{extract_year, to_db_path};
pub use model::{FamilyMember, Gender, MediaFile, Person, Relation, RelationKind, Residence, Tree, MOVE_REASONS};
