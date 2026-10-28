// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Import osób z plików GEDCOM i Excel. Oba źródła dają `ImportSource` (podgląd),
//! a `commit` zapisuje wybrane osoby do drzewa.

mod commit;
mod excel;
mod export;
mod gedcom;
mod inspection;
mod model;
mod places;

pub use commit::{commit, CommitResult};
pub use excel::{read_xlsx, write_template};
pub use export::export_gedcom;
pub use gedcom::{decode_text, format_date, parse_gedcom};
pub use inspection::{
    apply_corrections as inspection_apply, create_sheet as inspection_create, ApplyReport as InspectionApplyReport,
    SheetReport as InspectionSheetReport, FILE_NAME as INSPECTION_FILE,
};
pub use model::{ImportError, ImportSource, ImportedFamily, ImportedPerson, ImportedResidence};
pub use places::split_place;
