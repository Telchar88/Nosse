// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! "Trees" commands: the connection to Nosse's database, people, face detection and recognition, copying a photo to people's folders.
//! Rules: we save ONLY embeddings confirmed by a human; hints are filtered by lifespans
//! (a 2-year margin); people outside the family go into a separate tree and we do NOT create placeholder people for unknown faces.

use nosse_core::AppError;
use std::collections::HashMap;
use std::path::PathBuf;

use nosse_core::{extract_year, Person};
use nosse_photo_core::faces::{self, Face};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::link::{self, Link, NewPerson, PersonDto, TreeDto};
use crate::{err, AppState, Res};

pub const LIFESPAN_MARGIN: i32 = 2;

/// A face detected on the current preview (after rotation) together with the assigned person.
#[derive(Clone)]
pub struct FaceSlot {
    pub face: Face,
    pub embedding: Option<Vec<f32>>,
    pub person: Option<(String, String)>, // (id, the label "First Last")
}

#[derive(Serialize)]
pub struct LinkStatus {
    pub ok: bool,
    pub message: Option<AppError>,
    pub data_dir: String,
    pub trees: Vec<TreeDto>,
    pub models: bool,
    /// The database was opened by a newer version of the program.
    pub db_newer: Option<String>,
}

pub(crate) fn with_link<T>(state: &AppState, f: impl FnOnce(&Link) -> Res<T>) -> Res<T> {
    let g = state.link.lock().map_err(err)?;
    match g.as_ref() {
        Some(l) => f(l),
        None => Err(AppError::code("link.off")),
    }
}

/// (Re)opens Nosse's database and returns the trees. An error does not bring the program down — the window shows a message.
#[tauri::command]
pub fn link_open(state: tauri::State<AppState>) -> LinkStatus {
    let models = faces::detector_available() && faces::recognizer_available();
    let result = Link::open(&state.app_dir);
    let status = match &result {
        Ok(l) => LinkStatus {
            ok: true,
            message: None,
            data_dir: l.data_dir.to_string_lossy().to_string(),
            trees: l.trees().unwrap_or_default(),
            models,
            db_newer: l.newer.clone(),
        },
        Err(e) => LinkStatus { ok: false, message: Some(e.clone()), data_dir: String::new(), trees: vec![], models, db_newer: None },
    };
    if let Ok(mut g) = state.link.lock() {
        *g = result.ok();
    }
    status
}

#[tauri::command]
pub fn link_close(state: tauri::State<AppState>) {
    if let Ok(mut g) = state.link.lock() {
        *g = None;
    }
}

#[tauri::command]
pub fn link_persons(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<PersonDto>> {
    with_link(&state, |l| l.persons(tree_id))
}

#[tauri::command]
pub fn link_create_person(
    state: tauri::State<AppState>,
    person: NewPerson,
    tree_id: Option<Uuid>,
    outside: bool,
) -> Res<(PersonDto, String)> {
    with_link(&state, |l| {
        let tree = if outside {
            l.outside_tree()?
        } else {
            let id = tree_id.ok_or(AppError::code("tree.choose"))?;
            l.db.list_trees().map_err(err)?.into_iter().find(|t| t.id == id).ok_or(AppError::code("tree.missing"))?
        };
        Ok((l.create_person(&person, tree.id)?, tree.id.to_string()))
    })
}

// ---------- twarze ----------

#[derive(Serialize)]
pub struct FaceDto {
    pub index: usize,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub confidence: f32,
    pub person_id: Option<String>,
    pub person: Option<String>,
}

fn dto(i: usize, s: &FaceSlot) -> FaceDto {
    FaceDto {
        index: i,
        x: s.face.x,
        y: s.face.y,
        w: s.face.w,
        h: s.face.h,
        confidence: s.face.confidence,
        person_id: s.person.as_ref().map(|p| p.0.clone()),
        person: s.person.as_ref().map(|p| p.1.clone()),
    }
}

/// Detects faces on the current preview (after rotation). Boxes and assignments reset when the photo changes and on rotation.
#[tauri::command]
pub async fn faces_detect(state: tauri::State<'_, AppState>) -> Res<Vec<FaceDto>> {
    let img = state.session.lock().map_err(err)?.preview().cloned().ok_or(AppError::code("photo.none"))?;
    let found = tauri::async_runtime::spawn_blocking(move || faces::detect(&img, 640, 0.6, 0.3)).await.map_err(err)??;
    let mut s = state.session.lock().map_err(err)?;
    s.faces = found.into_iter().map(|face| FaceSlot { face, embedding: None, person: None }).collect();
    Ok(s.faces.iter().enumerate().map(|(i, f)| dto(i, f)).collect())
}

#[tauri::command]
pub fn faces_list(state: tauri::State<AppState>) -> Res<Vec<FaceDto>> {
    let s = state.session.lock().map_err(err)?;
    Ok(s.faces.iter().enumerate().map(|(i, f)| dto(i, f)).collect())
}

fn ensure_embedding(state: &AppState, index: usize) -> Res<Vec<f32>> {
    let (img, slot) = {
        let s = state.session.lock().map_err(err)?;
        let slot = s.faces.get(index).cloned().ok_or(AppError::code("face.missing"))?;
        if let Some(e) = &slot.embedding {
            return Ok(e.clone());
        }
        (s.preview().cloned().ok_or(AppError::code("photo.none"))?, slot)
    };
    let e = faces::embed(&img, &slot.face.landmarks)?;
    if let Some(s) = state.session.lock().map_err(err)?.faces.get_mut(index) {
        s.embedding = Some(e.clone());
    }
    Ok(e)
}

#[derive(Serialize)]
pub struct Suggestion {
    pub person_id: String,
    pub label: String,
    pub similarity: f32,
    pub verdict: &'static str,
    /// the age in the photo (when the photo year and birth year are known)
    pub age: Option<i32>,
}

#[derive(Serialize)]
pub struct Suggestions {
    pub list: Vec<Suggestion>,
    /// how many people were skipped because they were not alive in the photo's year
    pub skipped: usize,
}

/// Hints for faces: the best match from each person's embeddings; "not this person" embeddings (`is_negative`) reject a candidate.
#[tauri::command]
pub async fn faces_suggest(state: tauri::State<'_, AppState>, index: usize, photo_year: Option<i32>) -> Res<Suggestions> {
    let emb = ensure_embedding(&state, index)?;
    let rejected_for_this_face: Vec<String> = Vec::new();
    let _ = rejected_for_this_face;
    with_link(&state, |l| {
        let stored = l.db.list_face_embeddings(Some(faces::MODEL_NAME)).map_err(err)?;
        let mut best: HashMap<String, f32> = HashMap::new();
        let mut negative: HashMap<String, f32> = HashMap::new();
        for e in &stored {
            let sim = faces::similarity_of(&emb, &e.vector);
            if e.is_negative {
                let m = negative.entry(e.person_id.clone()).or_insert(-1.0);
                *m = m.max(sim);
            } else {
                let m = best.entry(e.person_id.clone()).or_insert(-1.0);
                *m = m.max(sim);
            }
        }
        let mut list = Vec::new();
        let mut skipped = 0;
        let mut ranked: Vec<(String, f32)> = best.into_iter().filter(|(_, s)| *s >= faces::SUGGEST_THRESHOLD).collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        for (pid, sim) in ranked {
            // a remembered rejection: this face is almost identical to a "NOT this person" embedding
            if negative.get(&pid).is_some_and(|n| *n >= 0.80) {
                continue;
            }
            let Ok(uid) = Uuid::parse_str(&pid) else { continue };
            let Some(p) = l.db.get_person(uid).map_err(err)? else { continue };
            let d = link::person_dto(&p);
            if let Some(year) = photo_year {
                let born = d.birth_year;
                let died = d.death_year;
                if born.is_some_and(|b| b > year + LIFESPAN_MARGIN) || died.is_some_and(|dy| dy < year - LIFESPAN_MARGIN) {
                    skipped += 1;
                    continue;
                }
            }
            let age = photo_year.zip(d.birth_year).map(|(y, b)| y - b).filter(|a| (0..=120).contains(a));
            list.push(Suggestion { person_id: pid, label: d.label, similarity: sim, verdict: faces::describe_similarity(sim), age });
            if list.len() >= 5 {
                break;
            }
        }
        Ok(Suggestions { list, skipped })
    })
}

/// Assigning a person to a face (confirmation by a human): computes the embedding and saves it to the database permanently.
#[tauri::command]
pub async fn faces_assign(state: tauri::State<'_, AppState>, index: usize, person_id: Uuid) -> Res<FaceDto> {
    let emb = ensure_embedding(&state, index)?;
    let (slot, file) = {
        let s = state.session.lock().map_err(err)?;
        (
            s.faces.get(index).cloned().ok_or(AppError::code("face.missing"))?,
            s.path().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        )
    };
    let person: Person = with_link(&state, |l| {
        // do not duplicate: if the person already has an almost identical embedding from the same file, we do not add a second one
        let dup = l.db.list_face_embeddings(Some(faces::MODEL_NAME)).map_err(err)?.into_iter().any(|e| {
            e.person_id == person_id.to_string() && !e.is_negative && e.source_file == file && faces::similarity_of(&e.vector, &emb) > 0.995
        });
        if !dup {
            let bx = format!("{},{},{},{}", slot.face.x, slot.face.y, slot.face.w, slot.face.h);
            l.db.add_face_embedding(
                &person_id.to_string(),
                faces::MODEL_NAME,
                &emb,
                slot.face.confidence,
                &file,
                &bx,
                &format!("Nosse Foto {}", env!("CARGO_PKG_VERSION")),
                false,
            )
            .map_err(err)?;
        }
        l.db.get_person(person_id).map_err(err)?.ok_or_else(|| AppError::code("person.missing"))
    })?;
    let mut s = state.session.lock().map_err(err)?;
    let label = link::person_dto(&person).tag;
    if let Some(f) = s.faces.get_mut(index) {
        f.person = Some((person_id.to_string(), label));
    }
    Ok(dto(index, &s.faces[index]))
}

/// Removes the label from a face (the previously saved embedding stays — it is deleted in the "Face memory" window).
#[tauri::command]
pub fn faces_unassign(state: tauri::State<AppState>, index: usize) -> Res<FaceDto> {
    let mut s = state.session.lock().map_err(err)?;
    let f = s.faces.get_mut(index).ok_or(AppError::code("face.missing"))?;
    f.person = None;
    Ok(dto(index, &s.faces[index]))
}

/// "NOT this person": saves a negative embedding — the program stops proposing this person for a face that looks like this.
#[tauri::command]
pub async fn faces_reject(state: tauri::State<'_, AppState>, index: usize, person_id: Uuid) -> Res<()> {
    let emb = ensure_embedding(&state, index)?;
    let (slot, file) = {
        let s = state.session.lock().map_err(err)?;
        (
            s.faces.get(index).cloned().ok_or(AppError::code("face.missing"))?,
            s.path().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        )
    };
    with_link(&state, |l| {
        let bx = format!("{},{},{},{}", slot.face.x, slot.face.y, slot.face.w, slot.face.h);
        l.db.add_face_embedding(
            &person_id.to_string(),
            faces::MODEL_NAME,
            &emb,
            slot.face.confidence,
            &file,
            &bx,
            &format!("Nosse Foto {}", env!("CARGO_PKG_VERSION")),
            true,
        )
        .map_err(err)?;
        Ok(())
    })
}

/// Sets the names of the people in the photo (written to the result's EXIF tags); `None`/an empty list = leave alone / clear.
#[tauri::command]
pub fn set_people_tags(state: tauri::State<AppState>, names: Option<Vec<String>>) -> Res<()> {
    state.session.lock().map_err(err)?.people_tags = names;
    Ok(())
}

// ---------- "Face memory": browsing and deleting remembered embeddings ----------

#[derive(Serialize)]
pub struct MemoryRow {
    pub id: String,
    pub person_id: String,
    /// None = the person no longer exists (leftovers of a deleted person)
    pub person: Option<String>,
    pub source_file: String,
    pub created_by: String,
    pub created_at: String,
    pub negative: bool,
    pub model: String,
}

/// Everything remembered — with no filtering by model (otherwise entries from an old model would "vanish" without explanation).
#[tauri::command]
pub fn faces_memory_list(state: tauri::State<AppState>) -> Res<Vec<MemoryRow>> {
    with_link(&state, |l| {
        let mut rows: Vec<MemoryRow> = l
            .db
            .list_face_embeddings(None)
            .map_err(err)?
            .into_iter()
            .map(|e| {
                let person =
                    Uuid::parse_str(&e.person_id).ok().and_then(|u| l.db.get_person(u).ok().flatten()).map(|p| link::person_dto(&p).label);
                MemoryRow {
                    id: e.id,
                    person_id: e.person_id,
                    person,
                    source_file: e.source_file,
                    created_by: e.created_by,
                    created_at: e.created_at,
                    negative: e.is_negative,
                    model: e.model_name,
                }
            })
            .collect();
        rows.sort_by(|a, b| {
            a.person
                .clone()
                .unwrap_or_default()
                .to_lowercase()
                .cmp(&b.person.clone().unwrap_or_default().to_lowercase())
                .then(b.created_at.cmp(&a.created_at))
        });
        Ok(rows)
    })
}

#[tauri::command]
pub fn faces_memory_delete(state: tauri::State<AppState>, ids: Vec<String>) -> Res<usize> {
    with_link(&state, |l| {
        for id in &ids {
            l.db.delete_face_embedding(id).map_err(err)?;
        }
        Ok(ids.len())
    })
}

// ---------- copying to people's folders ----------

#[derive(Deserialize, Clone)]
pub struct TreeSave {
    pub tree_id: Option<Uuid>,
    pub person_ids: Vec<Uuid>,
    /// "jpg" = the JPG copy (when one was made), "source" = the source format
    pub copy_what: String,
    /// "Photo" | "Document"
    pub kind: String,
    /// A file with the same name and different content at the person's: "ask" (report and skip this person), "overwrite", "keep" (append "(2)"), "skip".
    #[serde(default = "ask")]
    pub on_conflict: String,
}

fn file_str(copy_what: &str, outputs: &[String]) -> String {
    match copy_what {
        "jpg" => outputs.iter().find(|o| o.to_lowercase().ends_with(".jpg") || o.to_lowercase().ends_with(".jpeg")).or(outputs.first()),
        _ => outputs.first(),
    }
    .cloned()
    .unwrap_or_default()
}

fn ask() -> String {
    "ask".into()
}

#[derive(Serialize, Clone)]
pub struct ConflictDto {
    pub person_id: String,
    pub label: String,
}

#[derive(Serialize, Default)]
pub struct TreeSaveReport {
    pub copied: usize,
    pub already: usize,
    pub skipped: usize,
    /// people who have a file with this name and different content (only for "ask"); `file` is the copied file
    pub conflicts: Vec<ConflictDto>,
    pub file: String,
    pub tags: String,
    pub failed: Vec<String>,
    pub marks: usize,
}

pub fn hex_upper(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// Copies the result to people's folders and saves the face boxes of the assigned people. Called AFTER the output files are written
/// (with EXIF tags) — so the copy has the same metadata. An error for one person does not stop the others.
#[allow(clippy::too_many_arguments)] // the preview and output file dimensions needed to rescale the face boxes
pub fn copy_to_tree(
    state: &AppState,
    outputs: &[String],
    ts: &TreeSave,
    tags: &str,
    faces: &[FaceSlot],
    preview_w: usize,
    preview_h: usize,
    out_w: usize,
    out_h: usize,
) -> Res<TreeSaveReport> {
    let mut report = TreeSaveReport { file: file_str(&ts.copy_what, outputs), tags: tags.to_string(), ..Default::default() };
    let file: PathBuf = match ts.copy_what.as_str() {
        "jpg" => outputs.iter().find(|o| o.to_lowercase().ends_with(".jpg") || o.to_lowercase().ends_with(".jpeg")).or(outputs.first()),
        _ => outputs.first(),
    }
    .map(PathBuf::from)
    .ok_or(AppError::code("file.noneToCopy"))?;
    let bytes = std::fs::read(&file).map_err(err)?;
    let (len, hash) = (bytes.len() as u64, {
        use sha2::{Digest, Sha256};
        hex_upper(&Sha256::digest(&bytes))
    });
    let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    with_link(state, |l| {
        let mut ids: Vec<Uuid> = ts.person_ids.clone();
        for f in faces {
            if let Some((pid, _)) = &f.person {
                if let Ok(u) = Uuid::parse_str(pid) {
                    if !ids.contains(&u) {
                        ids.push(u);
                    }
                }
            }
        }
        for pid in ids {
            if (ts.on_conflict == "ask" || ts.on_conflict == "skip")
                && l.db.attach_conflict(&l.data_dir, pid, &file, &ts.kind).unwrap_or(false)
            {
                if ts.on_conflict == "ask" {
                    let label =
                        l.db.get_person(pid).ok().flatten().map(|p| crate::link::person_dto(&p).label).unwrap_or_else(|| pid.to_string());
                    report.conflicts.push(ConflictDto { person_id: pid.to_string(), label });
                } else {
                    report.skipped += 1;
                }
                continue;
            }
            match l.db.attach_file_with(&l.data_dir, pid, ts.tree_id, &file, &ts.kind, tags, "", "None", ts.on_conflict == "overwrite") {
                Ok(a) => {
                    if a.already_had {
                        report.already += 1
                    } else {
                        report.copied += 1
                    }
                }
                Err(e) => report.failed.push(format!("{pid}: {e}")),
            }
        }
        // face boxes: preview coordinates rescaled to the saved file's size
        let (kx, ky) = (out_w as f64 / preview_w.max(1) as f64, out_h as f64 / preview_h.max(1) as f64);
        for f in faces {
            if let Some((pid, _)) = &f.person {
                let r = l.db.upsert_face_mark(
                    pid,
                    len,
                    &hash,
                    &name,
                    (f.face.x as f64 * kx).round() as i32,
                    (f.face.y as f64 * ky).round() as i32,
                    (f.face.w as f64 * kx).round() as i32,
                    (f.face.h as f64 * ky).round() as i32,
                );
                if r.is_ok() {
                    report.marks += 1;
                }
            }
        }
        Ok(())
    })?;
    Ok(report)
}

/// Resolving name collisions asked about after the save: copies `file` to the people on the list according to the chosen decision.
#[tauri::command]
pub fn resolve_conflicts(
    state: tauri::State<AppState>,
    file: String,
    person_ids: Vec<Uuid>,
    tree_id: Option<Uuid>,
    kind: String,
    tags: String,
    policy: String,
) -> Res<TreeSaveReport> {
    let mut report = TreeSaveReport::default();
    if policy == "skip" {
        report.skipped = person_ids.len();
        return Ok(report);
    }
    let path = PathBuf::from(&file);
    with_link(&state, |l| {
        for pid in person_ids {
            match l.db.attach_file_with(&l.data_dir, pid, tree_id, &path, &kind, &tags, "", "None", policy == "overwrite") {
                Ok(a) => {
                    if a.already_had {
                        report.already += 1
                    } else {
                        report.copied += 1
                    }
                }
                Err(e) => report.failed.push(format!("{pid}: {e}")),
            }
        }
        Ok(())
    })?;
    Ok(report)
}

/// A year from text (for the photo year taken from the description).
#[tauri::command]
pub fn year_of_text(text: String) -> Option<i32> {
    extract_year(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Session;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    #[test]
    fn zapis_do_drzewa_kopiuje_plik_osobom_i_zapisuje_ramki_raz() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("dane");
        let link = Link { db: nosse_db::Db::open_in_memory().unwrap(), data_dir: data.clone(), newer: None };
        let tree = link.db.create_tree("Rodzina").unwrap();
        let a = link
            .create_person(
                &NewPerson {
                    first_name: "Anna".into(),
                    last_name: "Nowak".into(),
                    maiden_name: String::new(),
                    gender: "Female".into(),
                    birth_year: Some(1905),
                    notes: String::new(),
                },
                tree.id,
            )
            .unwrap();
        let b = link
            .create_person(
                &NewPerson {
                    first_name: "Jan".into(),
                    last_name: "Nowak".into(),
                    maiden_name: String::new(),
                    gender: "Male".into(),
                    birth_year: Some(1900),
                    notes: String::new(),
                },
                tree.id,
            )
            .unwrap();
        let state = AppState {
            session: Mutex::new(Session::default()),
            link: Mutex::new(Some(link)),
            queue: crate::queue::QueueStore { file: tmp.path().join("kolejka.json") },
            app_dir: tmp.path().to_path_buf(),
            batch_cancel: Arc::new(AtomicBool::new(false)),
            updates: Default::default(),
        };
        let out = tmp.path().join("wynik.jpg");
        std::fs::write(&out, b"JPEGDATA").unwrap();
        let slot = |pid: &str, name: &str, x: i32| FaceSlot {
            face: Face { x, y: 10, w: 40, h: 50, confidence: 0.9, landmarks: [(0.0, 0.0); 5] },
            embedding: None,
            person: Some((pid.into(), name.into())),
        };
        let faces = vec![slot(&a.id, "Anna Nowak", 20)];
        let ts = TreeSave {
            tree_id: Some(tree.id),
            person_ids: vec![Uuid::parse_str(&b.id).unwrap()],
            copy_what: "jpg".into(),
            kind: "Photo".into(),
            on_conflict: "ask".into(),
        };
        // a 100×100 preview, a saved file of 400×400 → the box scaled ×4
        let r =
            copy_to_tree(&state, &[out.to_string_lossy().to_string()], &ts, "Anna Nowak; Jan Nowak", &faces, 100, 100, 400, 400).unwrap();
        assert_eq!((r.copied, r.already, r.marks, r.failed.len()), (2, 0, 1, 0));
        let g = state.link.lock().unwrap();
        let l = g.as_ref().unwrap();
        for p in [&a, &b] {
            let media = l.db.list_person_media(Uuid::parse_str(&p.id).unwrap()).unwrap();
            assert_eq!(media.len(), 1);
            assert!(data.join(&media[0].file_path).is_file());
            assert_eq!(media[0].description, "Anna Nowak; Jan Nowak");
        }
        let marks: Vec<_> = l.db.raw_rows("photo_face_marks").unwrap().into_iter().filter(|m| m.deleted_at.is_none()).collect();
        assert_eq!(marks.len(), 1);
        assert_eq!((marks[0].fields["x"].as_deref(), marks[0].fields["w"].as_deref()), (Some("80"), Some("160")));
        drop(g);
        // saving the same file a second time: nothing new is created, the box is updated rather than duplicated
        let r2 = copy_to_tree(&state, &[out.to_string_lossy().to_string()], &ts, "x", &faces, 100, 100, 400, 400).unwrap();
        assert_eq!((r2.copied, r2.already), (0, 2));
        let g = state.link.lock().unwrap();
        assert_eq!(g.as_ref().unwrap().db.raw_rows("photo_face_marks").unwrap().iter().filter(|m| m.deleted_at.is_none()).count(), 1);
    }
}
