// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Saving results (full resolution, EXIF metadata) and processing a whole directory.

use nosse_core::AppError;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use nosse_photo_core::exif::{Exif, PhotoMeta};
use nosse_photo_core::imageio;
use nosse_photo_core::pipeline;
use nosse_photo_core::settings::{BrushSettings, RetouchSettings};
use nosse_photo_core::straighten::{self};
use nosse_photo_core::Img;
use serde::{Deserialize, Serialize};
use tauri::Emitter;

use crate::editing::RectDto;
use crate::session::OutputNames;
use crate::{err, facecmd, AppState, Res};

#[derive(Deserialize, Clone)]
pub struct SaveOptions {
    dest_dir: String,
    add_suffix: bool,
    also_jpeg: bool,
    jpeg_quality: u8,
    tiff_lzw: bool,
}

#[derive(Serialize)]
pub struct Saved {
    files: Vec<String>,
    tree: Option<facecmd::TreeSaveReport>,
}

/// `meta` = (the description typed by the user, people's names) appended to the result's metadata.
pub type MetaEdits = (Option<PhotoMeta>, Option<Vec<String>>);

pub fn write_outputs(src_path: &Path, result: &Img, o: &SaveOptions, meta: &MetaEdits) -> Res<Vec<String>> {
    let names = OutputNames::build(src_path, Path::new(&o.dest_dir), o.add_suffix, o.also_jpeg);
    std::fs::create_dir_all(&o.dest_dir).map_err(|e| format!("Nie można utworzyć katalogu docelowego: {e}"))?;
    let targets: Vec<PathBuf> = names.files.iter().map(|t| free_target(src_path, t)).collect();
    // The source's EXIF metadata always carries over to the result (also when we overwrite the original); dimensions and
    // orientation do not. The first target may be the source itself, so it is written last.
    for target in targets.iter().rev() {
        imageio::save_with_metadata(result, src_path, std::slice::from_ref(target), o.jpeg_quality, o.tiff_lzw, |x| {
            if let Some(m) = &meta.0 {
                m.apply(x);
            }
            if let Some(people) = &meta.1 {
                let joined = people.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("; ");
                if joined.is_empty() {
                    x.remove(nosse_photo_core::exif::TAG_XP_KEYWORDS)
                } else {
                    x.set_xp(nosse_photo_core::exif::TAG_XP_KEYWORDS, &joined)
                }
            }
            let mark = if ext_of(target) == ext_of(src_path) { String::new() } else { format!("{CONVERTED}{})", ext_of(src_path)) };
            x.set_ascii(nosse_photo_core::exif::TAG_SOFTWARE, &format!("Nosse Foto {}{mark}", env!("CARGO_PKG_VERSION")));
        })
        .map_err(err)?;
    }
    Ok(targets.iter().map(|t| t.to_string_lossy().to_string()).collect())
}

/// Ends the `Software` tag of a result saved in another format than its source: `Nosse Foto 2.0.8 (from .tif)`.
const CONVERTED: &str = " (from .";

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The source format of a result that we saved in another format (`None` = any other file).
fn converted_from(file: &Path) -> Option<String> {
    let software = Exif::from_file(file)?.get_ascii(nosse_photo_core::exif::TAG_SOFTWARE)?;
    let (_, ext) = software.strip_prefix("Nosse Foto ")?.split_once(CONVERTED)?;
    Some(ext.trim_end_matches(')').to_string())
}

/// `scan.tif` and `scan.jpg` are two photos, but the JPG copy of the first has the name of the second. A result in another
/// format than the source replaces only our own earlier copy made from the same format; a result in the source's format does
/// not replace such a copy. Otherwise it gets a number: `scan_2.jpg`.
fn free_target(source: &Path, wanted: &Path) -> PathBuf {
    let same_file = |t: &Path| matches!((t.canonicalize(), source.canonicalize()), (Ok(a), Ok(b)) if a == b);
    let usable = |t: &Path| {
        if !t.exists() || same_file(t) {
            return true;
        }
        let from = converted_from(t);
        if ext_of(t) == ext_of(source) {
            from.is_none()
        } else {
            from == Some(ext_of(source))
        }
    };
    let stem = wanted.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let numbered = |n: u32| wanted.with_file_name(format!("{stem}_{n}.{}", ext_of(wanted)));
    std::iter::once(wanted.to_path_buf()).chain((2..).map(numbered)).find(|t| usable(t)).unwrap_or_else(|| wanted.to_path_buf())
}

/// The tags already in the file (or typed by the user) followed by the names that are not among them yet.
pub fn with_file_tags(path: &Path, edited: Option<&PhotoMeta>, names: Vec<String>) -> Vec<String> {
    let own = match edited {
        Some(m) => m.keywords.clone(),
        None => Exif::from_file(path).map(|x| PhotoMeta::read(&x).keywords).unwrap_or_default(),
    };
    let mut out: Vec<String> = own.split(';').map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect();
    for n in names {
        if !out.iter().any(|o| o.to_lowercase() == n.to_lowercase()) {
            out.push(n);
        }
    }
    out
}

/// Saves the current photo at full resolution (rotation, brush and retouch).
#[tauri::command]
pub async fn save_current(
    state: tauri::State<'_, AppState>,
    settings: RetouchSettings,
    brush: BrushSettings,
    options: SaveOptions,
    tree: Option<facecmd::TreeSave>,
) -> Res<Saved> {
    let (path, src, masks, meta, faces_now, preview_dims) = {
        let s = state.session.lock().map_err(err)?;
        let path = s.path().ok_or(AppError::code("photo.none"))?.to_path_buf();
        let src = s.full_rotated().ok_or(AppError::code("photo.none"))?;
        let masks = s.masks_for(src.w, src.h);
        let mut people: Vec<String> = s.people_tags.clone().unwrap_or_default();
        // people assigned to faces always go into the tags (no duplicates)
        for f in &s.faces {
            if let Some((_, label)) = &f.person {
                if !people.contains(label) {
                    people.push(label.clone());
                }
            }
        }
        // nobody chosen by hand, only faces recognized from memory: the file's own tags stay
        if s.people_tags.is_none() && !people.is_empty() {
            people = with_file_tags(&path, s.meta_edit.as_ref(), people);
        }
        let tags = if s.people_tags.is_some() || !people.is_empty() { Some(people) } else { None };
        (path, src, masks, (s.meta_edit.clone(), tags), s.faces.clone(), s.preview_size().unwrap_or((1, 1)))
    };
    let tags_text = meta.1.clone().unwrap_or_default().join("; ");
    let (files, out_dims) = tauri::async_runtime::spawn_blocking(move || -> Res<(Vec<String>, (usize, usize))> {
        let out = pipeline::apply(&src, &settings, Some(&masks), &brush, None).map_err(|_| "anulowano".to_string())?;
        let dims = (out.w, out.h);
        Ok((write_outputs(&path, &out, &options, &meta)?, dims))
    })
    .await
    .map_err(err)??;
    // copies to people's folders and face boxes — only after the output files are written (with tags)
    let tree_report = match &tree {
        Some(ts) => {
            Some(facecmd::copy_to_tree(&state, &files, ts, &tags_text, &faces_now, preview_dims.0, preview_dims.1, out_dims.0, out_dims.1)?)
        }
        None => None,
    };
    Ok(Saved { files, tree: tree_report })
}

/// "Save as…": the same as a normal save (full resolution, rotation, brush, metadata), but to a given file. Copies NOTHING to
/// the tree and does not mark the photo as saved — it is a one-off export alongside the normal flow.
#[tauri::command]
pub async fn save_as(
    state: tauri::State<'_, AppState>,
    settings: RetouchSettings,
    brush: BrushSettings,
    path: String,
    jpeg_quality: u8,
    tiff_lzw: bool,
) -> Res<String> {
    let (src_path, src, masks, meta) = {
        let s = state.session.lock().map_err(err)?;
        let p = s.path().ok_or(AppError::code("photo.none"))?.to_path_buf();
        let src = s.full_rotated().ok_or(AppError::code("photo.none"))?;
        let masks = s.masks_for(src.w, src.h);
        let people = s.people_tags.clone().map(|v| v.iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>());
        (p, src, masks, (s.meta_edit.clone(), people))
    };
    tauri::async_runtime::spawn_blocking(move || -> Res<String> {
        let mut target = PathBuf::from(&path);
        if target.extension().is_none() {
            target.set_extension("jpg");
        }
        let out = pipeline::apply(&src, &settings, Some(&masks), &brush, None).map_err(|_| "anulowano".to_string())?;
        imageio::save_with_metadata(&out, &src_path, std::slice::from_ref(&target), jpeg_quality, tiff_lzw, |x| {
            if let Some(m) = &meta.0 {
                m.apply(x);
            }
            if let Some(people) = &meta.1 {
                if people.is_empty() {
                    x.remove(nosse_photo_core::exif::TAG_XP_KEYWORDS)
                } else {
                    x.set_xp(nosse_photo_core::exif::TAG_XP_KEYWORDS, &people.join("; "))
                }
            }
            x.set_ascii(nosse_photo_core::exif::TAG_SOFTWARE, &format!("Nosse Foto {}", env!("CARGO_PKG_VERSION")));
        })
        .map_err(err)?;
        Ok(target.to_string_lossy().to_string())
    })
    .await
    .map_err(err)?
}

#[derive(Deserialize)]
pub struct BatchJob {
    path: String,
    settings: RetouchSettings,
    /// a rotation (a multiple of 90°) applied to this file
    rotation: i32,
    /// straightening and the source crop (the contract order: first the angle and crop, THEN the 90° rotation, THEN the retouch)
    #[serde(default)]
    angle: f64,
    #[serde(default)]
    crop: Option<RectDto>,
}

#[derive(Serialize, Clone)]
pub struct BatchProgress {
    pub index: usize,
    pub total: usize,
    pub path: String,
    pub ok: bool,
    pub message: String,
}

/// Batch processing in the background; progress through `batch-progress` events, the end: `batch-done`.
#[tauri::command]
pub fn batch_start<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<AppState>,
    jobs: Vec<BatchJob>,
    options: SaveOptions,
) -> Res<()> {
    let cancel = state.batch_cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    std::thread::spawn(move || {
        let total = jobs.len();
        let mut failed = 0usize;
        for (i, job) in jobs.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let path = PathBuf::from(&job.path);
            let r = (|| -> Res<()> {
                let img = imageio::load(&path).map_err(err)?;
                let img = if job.angle.abs() > 0.0 || job.crop.is_some() {
                    straighten::apply(&img, job.angle, job.crop.map(Into::into))
                } else {
                    img
                };
                let img = img.rotated(job.rotation);
                let out = pipeline::apply(&img, &job.settings, None, &BrushSettings::default(), Some(&cancel))
                    .map_err(|_| "anulowano".to_string())?;
                write_outputs(&path, &out, &options, &(None, None))?;
                Ok(())
            })();
            if r.is_err() {
                failed += 1;
            }
            let _ = app.emit(
                "batch-progress",
                BatchProgress {
                    index: i + 1,
                    total,
                    path: job.path,
                    ok: r.is_ok(),
                    message: r.err().map(|e| e.to_string()).unwrap_or_default(),
                },
            );
        }
        let _ =
            app.emit("batch-done", serde_json::json!({ "total": total, "failed": failed, "cancelled": cancel.load(Ordering::Relaxed) }));
    });
    Ok(())
}

#[tauri::command]
pub fn batch_cancel(state: tauri::State<AppState>) {
    state.batch_cancel.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rozpoznane_osoby_nie_kasuja_tagow_pliku() {
        let meta = PhotoMeta { keywords: "Ślub; Jan Nowak".into(), ..Default::default() };
        let names = vec!["jan nowak".to_string(), "Anna Nowak".to_string()];
        assert_eq!(with_file_tags(Path::new("brak.jpg"), Some(&meta), names.clone()), ["Ślub", "Jan Nowak", "Anna Nowak"]);
        assert_eq!(with_file_tags(Path::new("brak.jpg"), None, names.clone()), names);
    }

    #[test]
    fn kopia_jpg_nie_nadpisuje_innego_zdjecia_o_tej_samej_nazwie() {
        let dir = tempfile::tempdir().unwrap();
        let img = Img::new(16, 12);
        let (tif, jpg) = (dir.path().join("skan.tif"), dir.path().join("skan.jpg"));
        imageio::save(&img, &tif, 90, true).unwrap();
        imageio::save(&img, &jpg, 90, true).unwrap();
        let foreign = std::fs::read(&jpg).unwrap();
        let options = |dest: &Path, add_suffix| SaveOptions {
            dest_dir: dest.to_string_lossy().to_string(),
            add_suffix,
            also_jpeg: true,
            jpeg_quality: 90,
            tiff_lzw: true,
        };
        let save = |src: &Path, dest: &Path, suffix| -> Vec<String> {
            let files = write_outputs(src, &img, &options(dest, suffix), &(None, None)).unwrap();
            files.iter().map(|f| Path::new(f).file_name().unwrap().to_string_lossy().to_string()).collect()
        };
        // saving again replaces our own copy instead of multiplying files
        for _ in 0..2 {
            assert_eq!(save(&tif, dir.path(), false), ["skan.tif", "skan_2.jpg"]);
        }
        assert_eq!(std::fs::read(&jpg).unwrap(), foreign);
        // a shared output directory: the results of both photos stay, whichever goes first
        let (one, two) = (dir.path().join("a"), dir.path().join("b"));
        for _ in 0..2 {
            assert_eq!(save(&tif, &one, true), ["skan_retusz.tif", "skan_retusz.jpg"]);
            assert_eq!(save(&jpg, &one, true), ["skan_retusz_2.jpg"]);
            assert_eq!(save(&jpg, &two, true), ["skan_retusz.jpg"]);
            assert_eq!(save(&tif, &two, true), ["skan_retusz.tif", "skan_retusz_2.jpg"]);
        }
        // overwriting the original on request still works
        assert_eq!(save(&jpg, dir.path(), false), ["skan.jpg"]);
    }
}
