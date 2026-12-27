// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! "Trees" commands: the connection to Nosse's database, people, face detection and recognition, copying a photo to people's folders.
//! Rules: we save ONLY embeddings confirmed by a human; hints are filtered by lifespans
//! (a 2-year margin); people outside the family go into a separate tree and we do NOT create placeholder people for unknown faces.

use nosse_core::AppError;
use std::collections::HashMap;
use std::path::PathBuf;

use nosse_core::{extract_year, files::path_key, Person};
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

#[derive(Serialize)]
pub struct Detected {
    pub faces: Vec<FaceDto>,
    /// people remembered on this photo whose face was not found this time
    pub others: Vec<PersonDto>,
}

/// A face confirmed by a human, compared with the faces on the open photo.
struct Known {
    person_id: String,
    vector: Vec<f32>,
    /// confirmed on this very file
    here: bool,
    /// where on the current preview (the possible places; empty when it cannot be told)
    places: Vec<[f32; 4]>,
}

/// Different photos of one person reach about 0.89, different people 0.68: from here on it is a copy of the same photo.
const SAME_PHOTO: f32 = 0.95;

fn same_path(a: &str, b: &str) -> bool {
    path_key(a) == path_key(b)
}

/// "x,y,w,h" of a confirmed face; the program from before Nosse Foto used a preview of the same size.
fn parse_box(text: &str) -> Option<[f32; 4]> {
    let v: Vec<f32> = text.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (v.len() == 4 && v[2] > 0.0).then(|| [v[0], v[1], v[2], v[3]])
}

/// A box saved for the file, in the file as it is and after straightening by `angle` (like `straighten::rotate_fine`): the
/// human may have confirmed the face either before or after straightening.
fn on_preview(b: [f32; 4], angle: f64, (w, h): (usize, usize)) -> Vec<[f32; 4]> {
    if angle.abs() < 0.01 {
        return vec![b];
    }
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let (sin, cos) = (angle.to_radians() as f32).sin_cos();
    let (dx, dy) = (b[0] + b[2] / 2.0 - cx, b[1] + b[3] / 2.0 - cy);
    let (nx, ny) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
    vec![b, [nx - b[2] / 2.0, ny - b[3] / 2.0, b[2], b[3]]]
}

fn same_place(f: &Face, b: &[f32; 4]) -> bool {
    let (fx, fy) = (f.x as f32 + f.w as f32 / 2.0, f.y as f32 + f.h as f32 / 2.0);
    let near = 0.3 * b[2].min(f.w as f32);
    (fx - b[0] - b[2] / 2.0).abs() < near && (fy - b[1] - b[3] / 2.0).abs() < near
}

/// Which remembered face each found face is (an index into `known`). Only certain cases: the same file and place, or a face
/// practically identical. Anything less stays a suggestion for the human. A person appears once, the best match wins.
fn match_known(found: &[(Face, Vec<f32>)], known: &[Known]) -> Vec<Option<usize>> {
    let mut pairs = Vec::new();
    for (i, (face, emb)) in found.iter().enumerate() {
        for (k, kn) in known.iter().enumerate() {
            let sim = faces::similarity_of(emb, &kn.vector);
            let placed = kn.places.iter().any(|b| same_place(face, b));
            if sim >= SAME_PHOTO || kn.here && (sim >= 0.80 || placed && (sim >= 0.30 || kn.vector.is_empty())) {
                pairs.push((sim + if placed { 1.0 } else { 0.0 }, i, k));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = vec![None; found.len()];
    let mut used: Vec<&str> = Vec::new();
    for (_, i, k) in pairs {
        if out[i].is_none() && !used.contains(&known[k].person_id.as_str()) {
            out[i] = Some(k);
            used.push(&known[k].person_id);
        }
    }
    out
}

/// Everything remembered about faces that may concern the photo `path`: confirmed embeddings and the boxes saved for its content.
fn known_faces(l: &Link, path: &std::path::Path, angle: Option<f64>, preview: (usize, usize), full_w: usize) -> Res<Vec<Known>> {
    let file = path.to_string_lossy();
    let stored = l.db.list_face_embeddings(Some(faces::MODEL_NAME)).map_err(err)?;
    let rejected = |e: &nosse_db::FaceEmbedding| {
        stored.iter().any(|n| {
            n.is_negative
                && n.person_id == e.person_id
                && n.source_file == e.source_file
                && faces::similarity_of(&n.vector, &e.vector) >= 0.80
        })
    };
    let mut known: Vec<Known> = stored
        .iter()
        .filter(|e| !e.is_negative && !rejected(e))
        .map(|e| {
            let here = same_path(&e.source_file, &file);
            Known {
                person_id: e.person_id.clone(),
                vector: e.vector.clone(),
                here,
                places: angle.filter(|_| here).zip(parse_box(&e.face_box)).map(|(a, b)| on_preview(b, a, preview)).unwrap_or_default(),
            }
        })
        .collect();
    if let Ok(bytes) = std::fs::read(path) {
        use sha2::{Digest, Sha256};
        let k = preview.0 as f32 / full_w.max(1) as f32;
        for (person_id, b) in l.db.face_marks(bytes.len() as u64, &hex_upper(&Sha256::digest(&bytes))).map_err(err)? {
            let places = angle.map(|a| on_preview(b.map(|v| v as f32 * k), a, preview)).unwrap_or_default();
            known.push(Known { person_id, vector: Vec::new(), here: true, places });
        }
    }
    Ok(known)
}

/// Detects faces on the current preview (after rotation) and labels those that were already confirmed on this photo.
/// `None` = the photo changed in the meantime and the result is of no use.
#[tauri::command]
pub async fn faces_detect(state: tauri::State<'_, AppState>) -> Res<Option<Detected>> {
    let (img, path, epoch, angle, full_w) = {
        let s = state.session.lock().map_err(err)?;
        let img = s.preview().cloned().ok_or(AppError::code("photo.none"))?;
        let path = s.path().ok_or(AppError::code("photo.none"))?.to_path_buf();
        (img, path, s.epoch, s.angle_only(), s.full_source().map_or(1, |f| f.w))
    };
    let preview = (img.w, img.h);
    let found = tauri::async_runtime::spawn_blocking(move || -> Res<Vec<(Face, Vec<f32>)>> {
        let embed = faces::recognizer_available();
        let found = faces::detect(&img, 640, 0.6, 0.3)?;
        Ok(found
            .into_iter()
            .map(|f| {
                let e = if embed { faces::embed(&img, &f.landmarks).unwrap_or_default() } else { Vec::new() };
                (f, e)
            })
            .collect())
    })
    .await
    .map_err(err)??;
    let (labels, others) = if state.link.lock().map_err(err)?.is_some() {
        with_link(&state, |l| remembered(l, &found, &known_faces(l, &path, angle, preview, full_w)?))?
    } else {
        (vec![None; found.len()], Vec::new())
    };
    let mut s = state.session.lock().map_err(err)?;
    if s.epoch != epoch {
        return Ok(None);
    }
    s.faces = found
        .into_iter()
        .zip(labels)
        .map(|((face, e), person)| FaceSlot { face, embedding: (!e.is_empty()).then_some(e), person })
        .collect();
    Ok(Some(Detected { faces: s.faces.iter().enumerate().map(|(i, f)| dto(i, f)).collect(), others }))
}

type Labels = Vec<Option<(String, String)>>;

/// Labels for the found faces and the people remembered on this file whose face was not found. Deleted people are left out.
fn remembered(l: &Link, found: &[(Face, Vec<f32>)], known: &[Known]) -> Res<(Labels, Vec<PersonDto>)> {
    let person = |id: &str| -> Res<Option<PersonDto>> {
        let Ok(u) = Uuid::parse_str(id) else { return Ok(None) };
        Ok(l.db.get_person(u).map_err(err)?.map(|p| link::person_dto(&p)))
    };
    let mut labels: Labels = Vec::new();
    for k in match_known(found, known) {
        labels.push(match k {
            Some(k) => person(&known[k].person_id)?.map(|p| (p.id, p.tag)),
            None => None,
        });
    }
    let mut others: Vec<PersonDto> = Vec::new();
    for k in known.iter().filter(|k| k.here) {
        let listed = labels.iter().flatten().any(|(id, _)| *id == k.person_id) || others.iter().any(|o| o.id == k.person_id);
        if !listed {
            others.extend(person(&k.person_id)?);
        }
    }
    Ok((labels, others))
}

#[tauri::command]
pub fn faces_list(state: tauri::State<AppState>) -> Res<Vec<FaceDto>> {
    let s = state.session.lock().map_err(err)?;
    Ok(s.faces.iter().enumerate().map(|(i, f)| dto(i, f)).collect())
}

fn ensure_embedding(state: &AppState, index: usize) -> Res<Vec<f32>> {
    let (img, slot, epoch) = {
        let s = state.session.lock().map_err(err)?;
        let slot = s.faces.get(index).cloned().ok_or(AppError::code("face.missing"))?;
        if let Some(e) = &slot.embedding {
            return Ok(e.clone());
        }
        (s.preview().cloned().ok_or(AppError::code("photo.none"))?, slot, s.epoch)
    };
    let e = faces::embed(&img, &slot.face.landmarks)?;
    let mut s = state.session.lock().map_err(err)?;
    if s.epoch != epoch {
        return Err(AppError::code("face.missing"));
    }
    if let Some(f) = s.faces.get_mut(index) {
        f.embedding = Some(e.clone());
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
    fn zapamietana_twarz_wraca_tylko_gdy_to_na_pewno_ona() {
        let face = |x: i32| Face { x, y: 100, w: 100, h: 120, confidence: 0.9, landmarks: [(0.0, 0.0); 5] };
        let vec_of = |sim: f32| vec![sim, (1.0 - sim * sim).sqrt()];
        let known = |id: &str, here, place| Known { person_id: id.into(), vector: vec![1.0, 0.0], here, places: Vec::from_iter(place) };
        let at = |x: f32| Some([x, 100.0, 100.0, 120.0]);
        let one = |sim, k: Known| match_known(&[(face(100), vec_of(sim))], &[k])[0].is_some();
        // this file: the place decides, without it the similarity has to be high
        assert!(one(0.45, known("a", true, at(105.0))));
        assert!(!one(0.45, known("a", true, at(300.0))));
        assert!(!one(0.70, known("a", true, None)));
        assert!(one(0.85, known("a", true, None)));
        // another photo of a similar person is only a suggestion, a copy of the same photo is certain
        assert!(!one(0.89, known("a", false, None)));
        assert!(one(0.97, known("a", false, None)));
        // a person appears once, at their own place
        let found = [(face(100), vec_of(0.9)), (face(400), vec_of(0.85))];
        assert_eq!(match_known(&found, &[known("a", true, at(400.0))]), vec![None, Some(0)]);
        assert_eq!(parse_box("160,80,16,32"), Some([160.0, 80.0, 16.0, 32.0]));
        assert_eq!(parse_box(""), None);
        // straightening by a quarter turn is not real, but easy to follow: the right edge goes to the bottom
        let turned = on_preview([890.0, 490.0, 20.0, 20.0], 90.0, (1000, 1000));
        assert!((turned[1][0] - 490.0).abs() < 0.1 && (turned[1][1] - 890.0).abs() < 0.1, "{turned:?}");
    }

    #[test]
    fn osoby_zapamietane_na_pliku_wracaja_takze_bez_znalezionej_twarzy() {
        let tmp = tempfile::tempdir().unwrap();
        let link = Link { db: nosse_db::Db::open_in_memory().unwrap(), data_dir: tmp.path().join("dane"), newer: None };
        let tree = link.db.create_tree("Rodzina").unwrap();
        let new = |first: &str| NewPerson {
            first_name: first.into(),
            last_name: "Nowak".into(),
            maiden_name: String::new(),
            gender: "Unknown".into(),
            birth_year: None,
            notes: String::new(),
        };
        let (a, b) = (link.create_person(&new("Anna"), tree.id).unwrap(), link.create_person(&new("Jan"), tree.id).unwrap());
        let photo = tmp.path().join("Foto.jpg");
        std::fs::write(&photo, b"DANE").unwrap();
        let mut file = photo.to_string_lossy().replace('\\', "/");
        if cfg!(windows) {
            file = file.to_uppercase(); // letter case in the path does not matter there
        }
        let add = |id: &str, v: &[f32], src: &str, bx: &str| {
            link.db.add_face_embedding(id, faces::MODEL_NAME, v, 0.9, src, bx, "Nosse Foto 2.0.9", false).unwrap()
        };
        add(&a.id, &[1.0, 0.0], &file, "100,100,100,120");
        add(&b.id, &[0.0, 1.0], &file, "500,100,100,120");
        let found = [(Face { x: 98, y: 103, w: 100, h: 120, confidence: 0.9, landmarks: [(0.0, 0.0); 5] }, vec![1.0, 0.0])];
        let known = known_faces(&link, &photo, Some(0.0), (1800, 1200), 3600).unwrap();
        let (labels, others) = remembered(&link, &found, &known).unwrap();
        assert_eq!(labels, vec![Some((a.id.clone(), "Anna Nowak".to_string()))]);
        assert_eq!(others.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), [b.id.as_str()]);
        // another photo knows nothing about them
        std::fs::write(tmp.path().join("inne.jpg"), b"INNE").unwrap();
        let other = known_faces(&link, &tmp.path().join("inne.jpg"), Some(0.0), (1800, 1200), 3600).unwrap();
        assert!(remembered(&link, &[], &other).unwrap().1.is_empty());
        // a saved copy is recognized by its content: the box is in the file's pixels, the preview is half of it
        use sha2::{Digest, Sha256};
        link.db.upsert_face_mark(&b.id, 4, &hex_upper(&Sha256::digest(b"INNE")), "inne.jpg", 200, 200, 200, 240).unwrap();
        let known = known_faces(&link, &tmp.path().join("inne.jpg"), Some(0.0), (1800, 1200), 3600).unwrap();
        let found = [(found[0].0.clone(), vec![0.6, 0.8])];
        assert_eq!(remembered(&link, &found, &known).unwrap().0, vec![Some((b.id.clone(), "Jan Nowak".to_string()))]);
    }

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
