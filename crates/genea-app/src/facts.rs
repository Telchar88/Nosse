// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Fakty z życia, uczestnicy faktów i źródła.

use uuid::Uuid;

use crate::{err, AppState, Res};

use genea_core::facts::{EventRecord, FactsView, ParticipantRecord, SourceListItem, SourceRecord};

/// Zdarzenia i małżeństwa osoby + znaczniki przy datach. „Poświadczona” = osoba ma plik-akt danego rodzaju
/// i ten plik naprawdę leży na dysku (jak w wersji Windows); sam wpis w bazie nie wystarcza.
#[tauri::command]
pub fn list_facts(state: tauri::State<AppState>, person_id: Uuid) -> Res<FactsView> {
    let db = state.db.lock().map_err(err)?;
    let mut v = db.person_facts(person_id).map_err(err)?;
    let media = db.list_person_media(person_id).map_err(err)?;
    let has = |cert: &str| media.iter().any(|m| m.certificate_type == cert && state.data_dir.join(&m.file_path).is_file());
    if has("BirthCertificate") {
        v.birth_badge = "certificate".into();
    }
    if has("DeathCertificate") {
        v.death_badge = "certificate".into();
    }
    let marriage_cert = has("MarriageCertificate");
    for f in v.facts.iter_mut().filter(|f| f.owner == "marriage") {
        f.certified = marriage_cert;
    }
    Ok(v)
}

#[tauri::command]
pub fn save_event(state: tauri::State<AppState>, event: EventRecord, participants: Vec<ParticipantRecord>) -> Res<()> {
    state.db.lock().map_err(err)?.save_event(&event, &participants).map_err(err)
}

#[tauri::command]
pub fn delete_event(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_event(id).map_err(err)
}

#[tauri::command]
pub fn save_marriage(
    state: tauri::State<AppState>,
    relationship_id: Uuid,
    date: String,
    place: String,
    notes: String,
    source_id: Option<Uuid>,
    witnesses: Vec<ParticipantRecord>,
) -> Res<()> {
    state.db.lock().map_err(err)?.save_marriage(relationship_id, &date, &place, &notes, source_id, &witnesses).map_err(err)
}

#[tauri::command]
pub fn list_sources(state: tauri::State<AppState>) -> Res<Vec<SourceListItem>> {
    state.db.lock().map_err(err)?.list_sources().map_err(err)
}

#[tauri::command]
pub fn save_source(state: tauri::State<AppState>, source: SourceRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_source(&source).map_err(err)
}

#[tauri::command]
pub fn delete_source(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_source(id).map_err(err)
}
