// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use rusqlite::Connection;

/// Migrations in order. When making a schema change, add a NEW file at the end;
/// never edit ones already released.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_meta.sql"),
    include_str!("../migrations/0003_residences.sql"),
    include_str!("../migrations/0004_gedcom_id.sql"),
    include_str!("../migrations/0005_sync_state.sql"),
    include_str!("../migrations/0006_sync_exports.sql"),
    include_str!("../migrations/0007_windows_parity_core.sql"),
    include_str!("../migrations/0008_tree_folder.sql"),
    include_str!("../migrations/0009_research.sql"),
];

pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

/// Wersja schematu zapisana w bazie (`PRAGMA user_version`).
pub fn current_version(conn: &Connection) -> rusqlite::Result<u32> {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
}

/// Runs missing migrations (the version is kept in `PRAGMA user_version`).
pub fn run(conn: &mut Connection) -> rusqlite::Result<()> {
    let current: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as u32)?;
        tx.commit()?;
    }
    Ok(())
}
