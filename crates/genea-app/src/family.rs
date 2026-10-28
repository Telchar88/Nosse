// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Rodzina: powiązania rodzic–dziecko, małżeństwa.

use genea_core::{FamilyMember, Relation};
use uuid::Uuid;

use crate::{err, AppState, Res};

#[tauri::command]
pub fn get_family(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<FamilyMember>> {
    state.db.lock().map_err(err)?.family_of(person_id).map_err(err)
}

/// Łączy dwie istniejące osoby: `relative` jest dla `person_id` ojcem, matką, mężem, żoną,
/// synem albo córką. Dla dziecka można podać drugiego rodzica.
#[tauri::command]
pub fn link_relative(
    state: tauri::State<AppState>,
    person_id: Uuid,
    relative_id: Uuid,
    relation: Relation,
    other_parent_id: Option<Uuid>,
) -> Res<()> {
    state.db.lock().map_err(err)?.link_relative(person_id, relative_id, relation, other_parent_id).map(|_| ()).map_err(err)
}

/// Usuwa powiązanie rodzinne (same osoby zostają).
#[tauri::command]
pub fn unlink_relative(state: tauri::State<AppState>, relationship_id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.remove_relationship(relationship_id).map_err(err)
}

#[tauri::command]
pub fn update_marriage(state: tauri::State<AppState>, relationship_id: Uuid, date: String, place: String, notes: String) -> Res<()> {
    state.db.lock().map_err(err)?.update_relationship(relationship_id, date.trim(), place.trim(), notes.trim()).map_err(err)
}
