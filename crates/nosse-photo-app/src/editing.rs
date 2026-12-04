// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Editing the open photo: opening, preview, retouch, rotation, straightening and crop, a description in metadata, the brush.

use nosse_core::AppError;
use std::path::PathBuf;

use nosse_photo_core::exif::{Exif, PhotoMeta};
use nosse_photo_core::imageio;
use nosse_photo_core::pipeline;
use nosse_photo_core::settings::{BrushMode, BrushSettings, RetouchSettings};
use nosse_photo_core::straighten::{self, RectRel};
use nosse_photo_core::Img;
use serde::{Deserialize, Serialize};
use tauri::ipc::Response;

use crate::{err, jpeg_bytes, AppState, Res, PREVIEW_MAX_SIDE};

#[derive(Serialize)]
pub struct Opened {
    width: usize,
    height: usize,
    preview_width: usize,
    preview_height: usize,
}

#[derive(Serialize)]
pub struct StraightenInfo {
    angle: f64,
    crop: RectDto,
    kept_percent: f64,
    worth_straightening: bool,
    worth_cropping: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct RectDto {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl From<RectDto> for RectRel {
    fn from(r: RectDto) -> RectRel {
        RectRel { x: r.x, y: r.y, w: r.w, h: r.h }
    }
}

/// Whether the photo looks like a scan to straighten/crop (a proposal; changes nothing).
#[tauri::command]
pub async fn detect_straighten(state: tauri::State<'_, AppState>) -> Res<Option<StraightenInfo>> {
    let full = state.session.lock().map_err(err)?.full_source().ok_or(AppError::code("photo.none"))?;
    let s = tauri::async_runtime::spawn_blocking(move || straighten::detect(&full)).await.map_err(err)?;
    Ok(s.filter(|s| s.anything()).map(|s| StraightenInfo {
        angle: s.angle_deg,
        crop: RectDto { x: s.crop.x, y: s.crop.y, w: s.crop.w, h: s.crop.h },
        kept_percent: s.kept_percent,
        worth_straightening: s.worth_straightening(),
        worth_cropping: s.worth_cropping(),
    }))
}

/// Straightens the SOURCE (the full image and the preview). Returns the preview size.
#[tauri::command]
pub async fn apply_straighten(state: tauri::State<'_, AppState>, angle: f64) -> Res<(usize, usize)> {
    let mut s = state.session.lock().map_err(err)?;
    s.straighten(angle);
    s.preview_size().ok_or_else(|| AppError::code("photo.none"))
}

/// Crops the SOURCE to a relative frame (coordinates AFTER straightening). Clears brush strokes.
#[tauri::command]
pub async fn apply_crop(state: tauri::State<'_, AppState>, crop: RectDto) -> Res<(usize, usize)> {
    let mut s = state.session.lock().map_err(err)?;
    s.crop(crop.into());
    s.preview_size().ok_or_else(|| AppError::code("photo.none"))
}

/// The straightening state of the current photo (for the queue and the batch): (angle, crop).
#[tauri::command]
pub fn applied_source_ops(state: tauri::State<AppState>) -> Res<(f64, Option<RectDto>)> {
    let s = state.session.lock().map_err(err)?;
    Ok((s.applied_angle, s.applied_crop.map(|r| RectDto { x: r.x, y: r.y, w: r.w, h: r.h })))
}

/// Loads a photo (full resolution + a shrunk preview) and resets the session state (rotation, brush).
#[tauri::command]
pub async fn open_image(state: tauri::State<'_, AppState>, path: String) -> Res<Opened> {
    let p = PathBuf::from(&path);
    let (full, base) = tauri::async_runtime::spawn_blocking(move || -> Res<(Img, Img)> {
        let full = imageio::load(&p).map_err(err)?;
        let base = full.downscaled(PREVIEW_MAX_SIDE);
        Ok((full, base))
    })
    .await
    .map_err(err)??;
    let mut s = state.session.lock().map_err(err)?;
    let opened = Opened { width: full.w, height: full.h, preview_width: base.w, preview_height: base.h };
    s.open(PathBuf::from(path), full, base);
    Ok(opened)
}

/// A preview of the original (after rotation) as JPEG.
#[tauri::command]
pub fn original_preview(state: tauri::State<AppState>) -> Res<Response> {
    let s = state.session.lock().map_err(err)?;
    let img = s.preview().ok_or(AppError::code("photo.none"))?;
    Ok(Response::new(jpeg_bytes(img, 92)?))
}

/// The retouch result as JPEG. `full_res` = processing at full resolution (slower, faithful to the saved output).
/// A call cancels the previous unfinished recomputation.
#[tauri::command]
pub async fn render(state: tauri::State<'_, AppState>, settings: RetouchSettings, brush: BrushSettings, full_res: bool) -> Res<Response> {
    let (src, masks, flag) = {
        let mut s = state.session.lock().map_err(err)?;
        s.cancel_running();
        let flag = s.new_job();
        let src = if full_res {
            s.full_rotated().ok_or(AppError::code("photo.none"))?
        } else {
            s.preview().cloned().ok_or(AppError::code("photo.none"))?
        };
        let masks = s.masks_for(src.w, src.h);
        (src, masks, flag)
    };
    let bytes = tauri::async_runtime::spawn_blocking(move || -> Res<Vec<u8>> {
        let out = pipeline::apply(&src, &settings, Some(&masks), &brush, Some(&flag)).map_err(|_| "anulowano".to_string())?;
        jpeg_bytes(&out, 92)
    })
    .await
    .map_err(err)??;
    Ok(Response::new(bytes))
}

/// The photo's description for the edit window: from the user's current changes or from the source file's metadata.
#[tauri::command]
pub fn get_photo_meta(state: tauri::State<AppState>) -> Res<PhotoMeta> {
    let s = state.session.lock().map_err(err)?;
    if let Some(m) = &s.meta_edit {
        return Ok(m.clone());
    }
    let path = s.path().ok_or(AppError::code("photo.none"))?;
    Ok(Exif::from_file(path).map(|x| PhotoMeta::read(&x)).unwrap_or_default())
}

/// Remembers the description that will go into the saved result (the source file is not changed).
#[tauri::command]
pub fn set_photo_meta(state: tauri::State<AppState>, meta: PhotoMeta) -> Res<()> {
    state.session.lock().map_err(err)?.meta_edit = Some(meta);
    Ok(())
}

#[tauri::command]
pub fn rotate(state: tauri::State<AppState>, delta: i32) -> Res<i32> {
    let mut s = state.session.lock().map_err(err)?;
    Ok(s.rotate(delta))
}

#[derive(Deserialize)]
pub struct Stroke {
    mode: BrushMode,
    /// points in preview coordinates (after rotation)
    points: Vec<(f32, f32)>,
    radius: f32,
    erase: bool,
}

#[tauri::command]
pub fn brush_stroke(state: tauri::State<AppState>, stroke: Stroke) -> Res<()> {
    let mut s = state.session.lock().map_err(err)?;
    s.paint(stroke.mode, &stroke.points, stroke.radius, stroke.erase);
    Ok(())
}

#[tauri::command]
pub fn brush_undo(state: tauri::State<AppState>) -> Res<bool> {
    Ok(state.session.lock().map_err(err)?.undo())
}

#[tauri::command]
pub fn brush_clear(state: tauri::State<AppState>) -> Res<()> {
    state.session.lock().map_err(err)?.clear_masks();
    Ok(())
}

#[tauri::command]
pub fn brush_has_marks(state: tauri::State<AppState>) -> Res<bool> {
    Ok(state.session.lock().map_err(err)?.has_marks())
}

/// A transparent PNG overlay (preview size) with the painted-over spots of each mode in color.
#[tauri::command]
pub fn brush_overlay(state: tauri::State<AppState>) -> Res<Response> {
    let s = state.session.lock().map_err(err)?;
    let (w, h) = s.preview().map(|p| (p.w, p.h)).ok_or(AppError::code("photo.none"))?;
    let mut rgba = vec![0u8; w * h * 4];
    for (mode, mask) in s.masks_iter() {
        let tint = match mode {
            BrushMode::Heal => [230, 60, 60],
            BrushMode::Smooth => [60, 140, 230],
            BrushMode::Lighten => [235, 200, 60],
            BrushMode::Darken => [150, 90, 220],
        };
        for i in 0..w * h {
            if mask.data[i] > 0 {
                rgba[i * 4..i * 4 + 3].copy_from_slice(&tint);
                rgba[i * 4 + 3] = rgba[i * 4 + 3].max(((mask.data[i] as u32 * 130) / 255) as u8);
            }
        }
    }
    let mut out = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new_with_quality(
            &mut out,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::NoFilter,
        ),
        &rgba,
        w as u32,
        h as u32,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(err)?;
    Ok(Response::new(out))
}
