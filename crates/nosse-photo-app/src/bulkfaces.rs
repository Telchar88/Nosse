// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Bulk face recognition: (1) "first embeddings" from photos already lying in people's folders, (2) "unknown faces in a directory"
//! (grouping similar faces, which a human assigns to a person with one click).
//! Both paths only PROPOSE: only an embedding that a human confirmed goes into the database. Candidates live in memory
//! until confirmed or the next scan.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use nosse_photo_core::faces;
use nosse_photo_core::imageio;
use serde::Serialize;
use tauri::ipc::Response;
use tauri::{Emitter, Manager};
use uuid::Uuid;

use crate::facecmd::with_link;
use crate::link;
use crate::{err, AppState, Res, PREVIEW_MAX_SIDE};

#[derive(Clone)]
struct Cand {
    id: u32,
    person_id: Option<String>,
    file: String,
    bx: (i32, i32, i32, i32),
    conf: f32,
    vec: Vec<f32>,
}

static CANDS: Mutex<Vec<Cand>> = Mutex::new(Vec::new());

#[derive(Serialize, Clone)]
struct Progress {
    index: usize,
    total: usize,
    name: String,
}

#[derive(Serialize)]
pub struct FaceRef {
    pub id: u32,
    pub file: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Serialize)]
pub struct SeedDto {
    pub face: FaceRef,
    pub person_id: String,
    pub label: String,
}

#[derive(Serialize)]
pub struct SeedReport {
    pub list: Vec<SeedDto>,
    pub photos_checked: usize,
    pub skipped_no_match: usize,
    pub persons: usize,
}

/// A photo's detected faces on a preview of the same size as in the main window (so the boxes are consistent with the rest of the program).
fn analyse(path: &Path) -> Result<Vec<(faces::Face, Vec<f32>)>, String> {
    let img = imageio::load(path).map_err(|e| e.to_string())?.downscaled(PREVIEW_MAX_SIDE);
    let mut out = Vec::new();
    for f in faces::detect(&img, 640, 0.6, 0.3)? {
        let e = faces::embed(&img, &f.landmarks)?;
        out.push((f, e));
    }
    Ok(out)
}

/// Adds face `idx` to the first group in which any face is similar enough (the "sure" threshold), or starts a new one.
fn place_in_group(groups: &mut Vec<Vec<usize>>, all: &[Cand], idx: usize) {
    let home = groups.iter().position(|g| g.iter().any(|&j| faces::similarity_of(&all[j].vec, &all[idx].vec) >= faces::SURE_THRESHOLD));
    match home {
        Some(g) => groups[g].push(idx),
        None => groups.push(vec![idx]),
    }
}

fn next_id(list: &[Cand]) -> u32 {
    list.iter().map(|c| c.id).max().map_or(1, |m| m + 1)
}

fn tags_of(description: &str) -> Vec<String> {
    description.split(';').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect()
}

/// Whether the photo's description lets us conclude that the only face in it is this person.
fn description_fits(description: &str, tag: &str, last_name: &str, loose: bool) -> bool {
    let tags = tags_of(description);
    if tags.is_empty() {
        return loose;
    }
    if tags.iter().all(|t| t == &tag.to_lowercase()) {
        return true;
    }
    loose && tags.len() == 1 && !last_name.is_empty() && tags[0].contains(&last_name.to_lowercase())
}

struct SeedWork {
    person_id: String,
    label: String,
    tag: String,
    last_name: String,
    files: Vec<(String, String)>, // (absolute path, description)
}

/// Looks among the tree's people's photos for ones showing exactly one face where the description matches the person.
/// Skips people who already have at least 3 embeddings. The result is PROPOSALS — `seed_apply` saves the approved ones.
#[tauri::command]
pub async fn seed_scan<R: tauri::Runtime>(app: tauri::AppHandle<R>, tree_id: Uuid, loose: bool) -> Res<SeedReport> {
    let state = app.state::<AppState>();
    let cancel = state.batch_cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    let (work, existing) = with_link(&state, |l| {
        let stored = l.db.list_face_embeddings(Some(faces::MODEL_NAME)).map_err(err)?;
        let mut work = Vec::new();
        for p in l.db.list_persons(tree_id).map_err(err)? {
            let pid = p.id.to_string();
            if stored.iter().filter(|e| e.person_id == pid && !e.is_negative).count() >= 3 {
                continue;
            }
            let d = link::person_dto(&p);
            let files: Vec<(String, String)> =
                l.db.list_person_media(p.id)
                    .map_err(err)?
                    .into_iter()
                    .filter(|m| m.kind == "Photo")
                    .map(|m| (l.data_dir.join(&m.file_path).to_string_lossy().to_string(), m.description))
                    .filter(|(f, _)| Path::new(f).is_file() && imageio::is_image_path(Path::new(f)))
                    .collect();
            if !files.is_empty() {
                work.push(SeedWork { person_id: pid, label: d.label, tag: d.tag, last_name: p.last_name.clone(), files });
            }
        }
        Ok((work, stored))
    })?;
    let persons = work.len();
    let total: usize = work.iter().map(|w| w.files.len()).sum();
    tauri::async_runtime::spawn_blocking(move || -> Res<SeedReport> {
        let mut cands: Vec<Cand> = Vec::new();
        let mut dtos = Vec::new();
        let (mut checked, mut no_match, mut done) = (0usize, 0usize, 0usize);
        let mut next = 1u32;
        'all: for w in &work {
            let mut found = 0;
            for (file, description) in &w.files {
                done += 1;
                if cancel.load(Ordering::Relaxed) {
                    break 'all;
                }
                let _ = app.emit(
                    "bulk-progress",
                    Progress { index: done, total, name: file.rsplit(['\\', '/']).next().unwrap_or("").to_string() },
                );
                if found >= 3 {
                    continue;
                }
                if !description_fits(description, &w.tag, &w.last_name, loose) {
                    no_match += 1;
                    continue;
                }
                let Ok(list) = analyse(Path::new(file)) else { continue };
                checked += 1;
                if list.len() != 1 {
                    continue;
                }
                let (f, e) = &list[0];
                if existing.iter().any(|x| {
                    x.person_id == w.person_id && !x.is_negative && x.source_file == *file && faces::similarity_of(&x.vector, e) > 0.995
                }) {
                    continue;
                }
                let c = Cand {
                    id: next,
                    person_id: Some(w.person_id.clone()),
                    file: file.clone(),
                    bx: (f.x, f.y, f.w, f.h),
                    conf: f.confidence,
                    vec: e.clone(),
                };
                next += 1;
                dtos.push(SeedDto {
                    face: FaceRef { id: c.id, file: c.file.clone(), x: f.x, y: f.y, w: f.w, h: f.h },
                    person_id: w.person_id.clone(),
                    label: w.label.clone(),
                });
                cands.push(c);
                found += 1;
            }
        }
        *CANDS.lock().map_err(err)? = cands;
        Ok(SeedReport { list: dtos, photos_checked: checked, skipped_no_match: no_match, persons })
    })
    .await
    .map_err(err)?
}

/// Saves the embeddings of approved candidates (`ids` from `seed_scan`).
#[tauri::command]
pub fn seed_apply(state: tauri::State<AppState>, ids: Vec<u32>) -> Res<usize> {
    let picked: Vec<Cand> = CANDS.lock().map_err(err)?.iter().filter(|c| ids.contains(&c.id) && c.person_id.is_some()).cloned().collect();
    with_link(&state, |l| {
        let mut n = 0;
        for c in &picked {
            let bx = format!("{},{},{},{}", c.bx.0, c.bx.1, c.bx.2, c.bx.3);
            l.db.add_face_embedding(
                c.person_id.as_deref().unwrap_or_default(),
                faces::MODEL_NAME,
                &c.vec,
                c.conf,
                &c.file,
                &bx,
                &format!("Nosse Foto {} (z folderów osób)", env!("CARGO_PKG_VERSION")),
                false,
            )
            .map_err(err)?;
            n += 1;
        }
        Ok(n)
    })
}

#[derive(Serialize)]
pub struct Suggest {
    pub person_id: String,
    pub label: String,
    pub similarity: f32,
}

#[derive(Serialize)]
pub struct Group {
    pub faces: Vec<FaceRef>,
    pub count: usize,
    pub suggestion: Option<Suggest>,
}

#[derive(Serialize)]
pub struct UnknownReport {
    pub groups: Vec<Group>,
    pub photos: usize,
    pub faces: usize,
}

/// Groups faces from a directory: joins the first group in which any face is similar enough (the "sure" threshold from `faces`).
/// A group gets a person hint if its faces match stored embeddings; nothing goes into the database without confirmation.
#[tauri::command]
pub async fn unknown_scan<R: tauri::Runtime>(app: tauri::AppHandle<R>, dir: String) -> Res<UnknownReport> {
    let state = app.state::<AppState>();
    let cancel = state.batch_cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    let files: Vec<PathBuf> = {
        let mut v: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map_err(|e| format!("Nie można odczytać katalogu: {e}"))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && imageio::is_image_path(p))
            .collect();
        v.sort();
        v
    };
    let stored = with_link(&state, |l| l.db.list_face_embeddings(Some(faces::MODEL_NAME)).map_err(err)).unwrap_or_default();
    let labels: std::collections::HashMap<String, String> = with_link(&state, |l| {
        let mut m = std::collections::HashMap::new();
        for pid in stored.iter().filter(|e| !e.is_negative).map(|e| e.person_id.clone()).collect::<HashSet<_>>() {
            if let Some(p) = Uuid::parse_str(&pid).ok().and_then(|u| l.db.get_person(u).ok().flatten()) {
                m.insert(pid, link::person_dto(&p).label);
            }
        }
        Ok(m)
    })
    .unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || -> Res<UnknownReport> {
        let total = files.len();
        let mut all: Vec<Cand> = Vec::new();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (i, f) in files.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let _ = app.emit(
                "bulk-progress",
                Progress { index: i + 1, total, name: f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() },
            );
            let Ok(list) = analyse(f) else { continue };
            for (face, e) in list {
                let idx = all.len();
                let id = next_id(&all);
                // a face already remembered as a known person is not "unknown" — but we leave it in the group with a hint
                all.push(Cand {
                    id,
                    person_id: None,
                    file: f.to_string_lossy().to_string(),
                    bx: (face.x, face.y, face.w, face.h),
                    conf: face.confidence,
                    vec: e,
                });
                place_in_group(&mut groups, &all, idx);
            }
        }
        let mut out = Vec::new();
        for g in &groups {
            // a hint: the person whose stored embedding is closest to any member of the group
            let mut best: Option<(String, f32)> = None;
            for &j in g {
                for e in stored.iter().filter(|e| !e.is_negative) {
                    let s = faces::similarity_of(&all[j].vec, &e.vector);
                    if s >= faces::SUGGEST_THRESHOLD && best.as_ref().is_none_or(|b| s > b.1) {
                        best = Some((e.person_id.clone(), s));
                    }
                }
            }
            let suggestion =
                best.and_then(|(pid, s)| labels.get(&pid).map(|l| Suggest { person_id: pid.clone(), label: l.clone(), similarity: s }));
            let mut faces_ref: Vec<FaceRef> = g
                .iter()
                .map(|&j| FaceRef {
                    id: all[j].id,
                    file: all[j].file.clone(),
                    x: all[j].bx.0,
                    y: all[j].bx.1,
                    w: all[j].bx.2,
                    h: all[j].bx.3,
                })
                .collect();
            faces_ref.truncate(40);
            out.push(Group { count: g.len(), faces: faces_ref, suggestion });
        }
        // largest groups first (faces that appear most often are the most worthwhile to name)
        out.sort_by_key(|g| std::cmp::Reverse(g.count));
        let n_faces = all.len();
        *CANDS.lock().map_err(err)? = all;
        Ok(UnknownReport { groups: out, photos: total, faces: n_faces })
    })
    .await
    .map_err(err)?
}

/// Approving a group: saves the embeddings of the chosen faces (at most 6 of the best confidence, in different files) as the person's embeddings.
#[tauri::command]
pub fn unknown_apply(state: tauri::State<AppState>, ids: Vec<u32>, person_id: Uuid) -> Res<usize> {
    let mut picked: Vec<Cand> = CANDS.lock().map_err(err)?.iter().filter(|c| ids.contains(&c.id)).cloned().collect();
    picked.sort_by(|a, b| b.conf.partial_cmp(&a.conf).unwrap_or(std::cmp::Ordering::Equal));
    let mut seen = HashSet::new();
    picked.retain(|c| seen.insert(c.file.clone()));
    picked.truncate(6);
    with_link(&state, |l| {
        let mut n = 0;
        for c in &picked {
            let bx = format!("{},{},{},{}", c.bx.0, c.bx.1, c.bx.2, c.bx.3);
            l.db.add_face_embedding(
                &person_id.to_string(),
                faces::MODEL_NAME,
                &c.vec,
                c.conf,
                &c.file,
                &bx,
                &format!("Nosse Foto {} (nieznane twarze)", env!("CARGO_PKG_VERSION")),
                false,
            )
            .map_err(err)?;
            n += 1;
        }
        Ok(n)
    })
}

/// A face crop (with a margin) as a ~96 px JPEG — for candidate lists. The box is in preview coordinates (`PREVIEW_MAX_SIDE`).
#[tauri::command]
pub async fn face_crop(file: String, x: i32, y: i32, w: i32, h: i32) -> Res<Response> {
    tauri::async_runtime::spawn_blocking(move || -> Res<Response> {
        let img = imageio::load(Path::new(&file)).map_err(err)?.downscaled(PREVIEW_MAX_SIDE);
        let m = (w.max(h) as f32 * 0.35) as i32;
        let (x0, y0) = ((x - m).max(0), (y - m).max(0));
        let (x1, y1) = ((x + w + m).min(img.w as i32), (y + h + m).min(img.h as i32));
        let (cw, ch) = ((x1 - x0).max(1) as usize, (y1 - y0).max(1) as usize);
        let mut crop = nosse_photo_core::img::Img::new(cw, ch);
        for yy in 0..ch {
            for xx in 0..cw {
                let s = ((y0 as usize + yy) * img.w + x0 as usize + xx) * 3;
                let d = (yy * cw + xx) * 3;
                crop.data[d..d + 3].copy_from_slice(&img.data[s..s + 3]);
            }
        }
        let out = crop.downscaled(96);
        Ok(Response::new(imageio::encode(&out, "jpg", 85, false).map_err(err)?))
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(id: u32, v: [f32; 2]) -> Cand {
        // wektor 128-wymiarowy o znanym kierunku (reszta zer)
        let mut vec = vec![0.0; faces::DIM];
        vec[0] = v[0];
        vec[1] = v[1];
        Cand { id, person_id: None, file: format!("{id}.jpg"), bx: (0, 0, 10, 10), conf: 0.9, vec }
    }

    #[test]
    fn podobne_twarze_trafiaja_do_jednej_grupy_a_rozne_do_osobnych() {
        let all = vec![cand(1, [1.0, 0.0]), cand(2, [0.99, 0.1]), cand(3, [0.0, 1.0]), cand(4, [0.05, 0.99])];
        let mut groups = Vec::new();
        for i in 0..all.len() {
            place_in_group(&mut groups, &all, i);
        }
        assert_eq!(groups, vec![vec![0, 1], vec![2, 3]]);
    }

    #[test]
    fn opis_zdjecia_pasuje_tylko_do_wlasciwej_osoby() {
        assert!(description_fits("Anna Nowak", "Anna Nowak", "Nowak", false));
        assert!(description_fits("anna nowak; Anna Nowak", "Anna Nowak", "Nowak", false));
        assert!(!description_fits("Anna Nowak; Jan Nowak", "Anna Nowak", "Nowak", false));
        assert!(!description_fits("", "Anna Nowak", "Nowak", false));
        assert!(description_fits("", "Anna Nowak", "Nowak", true));
        assert!(description_fits("Rodzina Nowak", "Anna Nowak", "Nowak", true));
        assert!(!description_fits("Rodzina Kowalski", "Anna Nowak", "Nowak", true));
    }
}
