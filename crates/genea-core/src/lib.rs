// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Genea's data model and domain logic (no GUI and no database).

pub mod error;
pub mod facts;
pub mod files;
pub mod folders;
pub mod locales;
pub mod model;
pub mod research;
pub mod services;

pub use error::AppError;
pub use folders::{extract_year, to_db_path};
pub use model::{FamilyMember, Gender, MediaFile, Person, Relation, RelationKind, Residence, Tree, MOVE_REASONS};
