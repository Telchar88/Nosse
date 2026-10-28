// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! `.genpak` exchange packages (ZIP): `manifest.json`, `dane.sqlite`, `files/...`.
//! The format is described in `docs/genpak.md` (shared by the Linux and Windows builds).

mod merge;
mod pack;
mod treepack;

pub use merge::{ApplyReport, Decisions, FieldDiff, RecordDiff, SyncPlan, SyncSession, TableCounts};
pub use pack::{export_genpak, import_full, read_manifest, ExportReport, ImportReport, Manifest, SyncError};
pub use pack::{FORMAT_NAME, FORMAT_VERSION};
pub use treepack::{export_tree, import_tree, read_tree_name, TreeExportReport, TreeImportReport};
