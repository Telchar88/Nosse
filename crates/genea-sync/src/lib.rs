//! Paczki wymiany `.genpak` (ZIP): `manifest.json`, `dane.sqlite`, `pliki/...`.
//! Format opisany w `docs/genpak.md` (wspólny dla wersji Linux i Windows).

mod merge;
mod pack;
mod treepack;

pub use pack::{export_genpak, import_full, read_manifest, ExportReport, ImportReport, Manifest, SyncError};
pub use treepack::{export_tree, import_tree, read_tree_name, TreeExportReport, TreeImportReport};
pub use pack::{FORMAT_NAME, FORMAT_VERSION};
pub use merge::{ApplyReport, Decisions, FieldDiff, RecordDiff, SyncPlan, SyncSession, TableCounts};
