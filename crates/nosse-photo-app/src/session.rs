// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The state of the open photo: original, preview, rotation, brush masks with undo, cancelling recomputations.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::facecmd::FaceSlot;
use nosse_photo_core::exif::PhotoMeta;
use nosse_photo_core::settings::BrushMode;
use nosse_photo_core::straighten::{self, RectRel};
use nosse_photo_core::{Gray, Img};

const UNDO_LIMIT: usize = 15;

#[derive(Default)]
pub struct Session {
    path: Option<PathBuf>,
    /// the original at full resolution, WITHOUT rotation
    full: Option<Arc<Img>>,
    /// the shrunk preview WITHOUT rotation
    base: Option<Img>,
    /// the preview AFTER rotation (the user draws on this one)
    rotated: Option<Img>,
    rotation: i32,
    masks: HashMap<BrushMode, Gray>,
    undo: Vec<(BrushMode, Gray)>,
    cancel: Option<Arc<AtomicBool>>,
    /// straightening and crop applied to this photo's SOURCE (needed to reproduce it in the queue/batch)
    pub applied_angle: f64,
    pub applied_crop: Option<RectRel>,
    /// the description typed by the user (written to the result; the source stays untouched)
    pub meta_edit: Option<PhotoMeta>,
    /// the names of people in the photo (they override the "Tags"; None = leave alone)
    pub people_tags: Option<Vec<String>>,
    /// faces detected on the current preview (after rotation); reset when the photo, rotation or crop changes
    pub faces: Vec<FaceSlot>,
    /// grows whenever the preview changes: a face result computed for an earlier preview is dropped
    pub epoch: u64,
}

impl Session {
    pub fn open(&mut self, path: PathBuf, full: Img, base: Img) {
        self.cancel_running();
        self.path = Some(path);
        self.full = Some(Arc::new(full));
        self.rotated = Some(base.clone());
        self.base = Some(base);
        self.rotation = 0;
        self.masks.clear();
        self.undo.clear();
        self.applied_angle = 0.0;
        self.applied_crop = None;
        self.meta_edit = None;
        self.people_tags = None;
        self.faces.clear();
        self.epoch += 1;
    }

    /// Replaces the source image ITSELF (original and preview) — rotation, brush and saving keep working unchanged.
    /// Changing the crop clears the brush masks (they would point at other places).
    fn replace_source(&mut self, f: impl Fn(&Img) -> Img) {
        if let (Some(full), Some(base)) = (&self.full, &self.base) {
            let (nf, nb) = (f(full), f(base));
            self.rotated = Some(nb.rotated(self.rotation));
            self.full = Some(Arc::new(nf));
            self.base = Some(nb);
            self.masks.clear();
            self.undo.clear();
            self.faces.clear();
            self.epoch += 1;
        }
    }

    pub fn straighten(&mut self, angle: f64) {
        self.replace_source(|i| straighten::rotate_fine(i, angle));
        self.applied_angle += angle;
    }

    pub fn crop(&mut self, rect: RectRel) {
        self.replace_source(|i| straighten::crop_relative(i, rect));
        self.applied_crop = Some(rect);
    }

    pub fn preview_size(&self) -> Option<(usize, usize)> {
        self.rotated.as_ref().map(|p| (p.w, p.h))
    }

    /// The original at full resolution (without the 90° rotation) — for straightening detection.
    pub fn full_source(&self) -> Option<Arc<Img>> {
        self.full.clone()
    }

    /// The straightening angle when that is the only difference between the preview and the file, so that positions saved for
    /// the file can be found on it. `None` = the preview is rotated or cropped.
    pub fn angle_only(&self) -> Option<f64> {
        (self.rotation == 0 && self.applied_crop.is_none()).then_some(self.applied_angle)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn preview(&self) -> Option<&Img> {
        self.rotated.as_ref()
    }

    /// The original after rotation (a copy; a 0° rotation also returns a copy, so the caller always has its own image).
    pub fn full_rotated(&self) -> Option<Img> {
        self.full.as_ref().map(|f| f.rotated(self.rotation))
    }

    pub fn rotate(&mut self, delta: i32) -> i32 {
        self.rotation = (self.rotation + delta).rem_euclid(360);
        self.faces.clear(); // after rotation the boxes would point at other places — detection starts over
        self.epoch += 1;
        if let Some(base) = &self.base {
            self.rotated = Some(base.rotated(self.rotation));
        }
        // the masks rotate with the photo (the undo snapshots too)
        for m in self.masks.values_mut() {
            *m = m.rotated(delta);
        }
        for (_, m) in self.undo.iter_mut() {
            *m = m.rotated(delta);
        }
        self.rotation
    }

    pub fn cancel_running(&mut self) {
        if let Some(f) = &self.cancel {
            f.store(true, Ordering::Relaxed);
        }
    }

    pub fn new_job(&mut self) -> Arc<AtomicBool> {
        let f = Arc::new(AtomicBool::new(false));
        self.cancel = Some(f.clone());
        f
    }

    // ---------- maski ----------

    pub fn masks_iter(&self) -> impl Iterator<Item = (BrushMode, &Gray)> {
        self.masks.iter().map(|(k, v)| (*k, v))
    }

    pub fn has_marks(&self) -> bool {
        self.masks.values().any(|m| m.count_nonzero() > 0)
    }

    pub fn clear_masks(&mut self) {
        self.masks.clear();
        self.undo.clear();
    }

    /// Masks at `w×h` resolution (copies; at full resolution enlarged — the blur at overlay hides the steps).
    pub fn masks_for(&self, w: usize, h: usize) -> HashMap<BrushMode, Gray> {
        self.masks
            .iter()
            .filter(|(_, m)| m.count_nonzero() > 0)
            .map(|(k, m)| {
                if m.w == w && m.h == h {
                    (*k, m.clone())
                } else {
                    let mut r = m.resized(w, h);
                    for v in r.data.iter_mut() {
                        *v = if *v > 127 { 255 } else { 0 };
                    }
                    (*k, r)
                }
            })
            .collect()
    }

    /// One brush stroke (the mask snapshot for undo is taken BEFORE the change).
    pub fn paint(&mut self, mode: BrushMode, points: &[(f32, f32)], radius: f32, erase: bool) {
        let Some(prev) = &self.rotated else { return };
        let (w, h) = (prev.w, prev.h);
        let mask = self.masks.entry(mode).or_insert_with(|| Gray::new(w, h));
        self.undo.push((mode, mask.clone()));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        let value = if erase { 0 } else { 255 };
        let r = radius.max(1.0);
        let step = (r / 3.0).max(1.0);
        let mut last: Option<(f32, f32)> = None;
        for &(x, y) in points {
            match last {
                None => stamp(mask, x, y, r, value),
                Some((lx, ly)) => {
                    let dist = ((x - lx).powi(2) + (y - ly).powi(2)).sqrt();
                    let n = (dist / step).ceil().max(1.0) as usize;
                    for i in 1..=n {
                        let t = i as f32 / n as f32;
                        stamp(mask, lx + (x - lx) * t, ly + (y - ly) * t, r, value);
                    }
                }
            }
            last = Some((x, y));
        }
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some((mode, m)) => {
                self.masks.insert(mode, m);
                true
            }
            None => false,
        }
    }
}

fn stamp(mask: &mut Gray, cx: f32, cy: f32, r: f32, value: u8) {
    let (w, h) = (mask.w as isize, mask.h as isize);
    let (x0, x1) = (((cx - r).floor() as isize).max(0), ((cx + r).ceil() as isize).min(w - 1));
    let (y0, y1) = (((cy - r).floor() as isize).max(0), ((cy + r).ceil() as isize).min(h - 1));
    let r2 = r * r;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            if dx * dx + dy * dy <= r2 {
                mask.data[(y * w + x) as usize] = value;
            }
        }
    }
}

// ---------- output file names (a single source of truth for single and batch saving) ----------

pub struct OutputNames {
    pub files: Vec<PathBuf>,
}

pub const SUFFIX: &str = "_retusz";

impl OutputNames {
    /// Always the source format (GIF/WebP are saved as PNG), and with `also_jpeg` additionally a .jpg copy (when the source is not a JPG).
    pub fn build(source: &Path, dest_dir: &Path, add_suffix: bool, also_jpeg: bool) -> OutputNames {
        let stem = source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "obraz".into());
        let ext = source.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let name = if add_suffix { format!("{stem}{SUFFIX}") } else { stem };
        let out_ext = match ext.as_str() {
            "gif" | "webp" => "png".to_string(),
            "jpeg" => "jpeg".to_string(),
            "" => "jpg".to_string(),
            e => e.to_string(),
        };
        let is_jpeg = matches!(out_ext.as_str(), "jpg" | "jpeg");
        let mut files = vec![dest_dir.join(format!("{name}.{out_ext}"))];
        if also_jpeg && !is_jpeg {
            files.push(dest_dir.join(format!("{name}.jpg")));
        }
        OutputNames { files }
    }
}

/// Natural order ("page2" before "page10"), regardless of letter case.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn chunks(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.to_lowercase().chars() {
            let d = c.is_ascii_digit();
            match out.last_mut() {
                Some((kind, text)) if *kind == d => text.push(c),
                _ => out.push((d, c.to_string())),
            }
        }
        out
    }
    let (ca, cb) = (chunks(a), chunks(b));
    for (x, y) in ca.iter().zip(cb.iter()) {
        let o = if x.0 && y.0 {
            let (nx, ny) = (x.1.trim_start_matches('0'), y.1.trim_start_matches('0'));
            nx.len().cmp(&ny.len()).then_with(|| nx.cmp(ny))
        } else {
            x.1.cmp(&y.1)
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    ca.len().cmp(&cb.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nazwy_wyjsciowe_jak_w_wersji_csharp() {
        let d = Path::new("D:/out");
        let o = OutputNames::build(Path::new("C:/a/Skan 1.TIF"), d, true, true);
        assert_eq!(o.files, vec![d.join("Skan 1_retusz.tif"), d.join("Skan 1_retusz.jpg")]);
        let o = OutputNames::build(Path::new("x.jpg"), d, false, true);
        assert_eq!(o.files, vec![d.join("x.jpg")]);
        let o = OutputNames::build(Path::new("x.gif"), d, false, false);
        assert_eq!(o.files, vec![d.join("x.png")]);
    }

    #[test]
    fn pedzel_rysuje_cofa_i_obraca_maski() {
        let mut s = Session::default();
        s.open(PathBuf::from("a.png"), Img::new(40, 20), Img::new(40, 20));
        s.paint(BrushMode::Heal, &[(5.0, 5.0), (15.0, 5.0)], 2.0, false);
        assert!(s.has_marks());
        let before = s.masks.get(&BrushMode::Heal).unwrap().count_nonzero();
        s.paint(BrushMode::Heal, &[(10.0, 5.0)], 3.0, true); // gumka
        assert!(s.masks.get(&BrushMode::Heal).unwrap().count_nonzero() < before);
        assert!(s.undo());
        assert_eq!(s.masks.get(&BrushMode::Heal).unwrap().count_nonzero(), before);
        s.rotate(90);
        let m = s.masks.get(&BrushMode::Heal).unwrap();
        assert_eq!((m.w, m.h), (20, 40));
        assert_eq!(m.count_nonzero(), before);
        assert_eq!(s.masks_for(40, 80).get(&BrushMode::Heal).unwrap().w, 40); // enlarged to full resolution
    }
}
