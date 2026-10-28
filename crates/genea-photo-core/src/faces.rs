// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Face detection (YuNet) and recognition (SFace) with ONNX models run through `tract` (pure Rust).
//! A port of OpenCV's `FaceDetector`/`FaceRecognizer`: the same 12-output YuNet decoder, the same embedding normalization.
//! The detection model gives a box and 5 landmarks (eyes, nose, mouth corners); an embedding = 128 numbers from an aligned 112×112 crop.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use tract_onnx::prelude::*;

use crate::img::Img;

pub const YUNET_FILE: &str = "yunet_2023mar.onnx";
pub const SFACE_FILE: &str = "sface_2021dec.onnx";
/// Stored with an embedding — embeddings from DIFFERENT models are not comparable.
pub const MODEL_NAME: &str = "sface_2021dec";
pub const DIM: usize = 128;
pub const SUGGEST_THRESHOLD: f32 = 0.45;
pub const SURE_THRESHOLD: f32 = 0.60;

#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub confidence: f32,
    /// 0,1 = eyes, 2 = nose, 3,4 = mouth corners (coordinates in pixels of the input image)
    pub landmarks: [(f32, f32); 5],
}

type Runnable = std::sync::Arc<TypedRunnableModel>;

struct Loaded {
    plan: Runnable,
    outputs: Vec<String>,
}

static DIRS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();

/// An extra directory where we look for models (besides the program directory and the `models/` next to it).
pub fn add_model_dir(p: impl Into<PathBuf>) {
    DIRS.get_or_init(|| Mutex::new(Vec::new())).lock().unwrap().push(p.into());
}

pub fn find_model(file: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = DIRS.get().map(|d| d.lock().unwrap().clone()).unwrap_or_default();
    if let Ok(env) = std::env::var("GENEA_MODELS") {
        dirs.push(PathBuf::from(env));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            dirs.push(d.to_path_buf());
            dirs.push(d.join("models"));
            dirs.push(d.join("../../models"));
            dirs.push(d.join("../../../models"));
        }
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"));
    dirs.into_iter().map(|d| d.join(file)).find(|p| p.is_file())
}

pub fn detector_available() -> bool {
    find_model(YUNET_FILE).is_some()
}
pub fn recognizer_available() -> bool {
    find_model(SFACE_FILE).is_some()
}

fn load(path: &Path, shape: [usize; 4]) -> Result<Loaded, String> {
    let model = tract_onnx::onnx()
        .with_ignore_value_info(true) // the intermediate shapes in the file are fixed at 640×640 — we compute the dimensions ourselves
        .model_for_path(path)
        .and_then(|m| m.with_input_fact(0, f32::fact(shape).into()))
        .and_then(|m| m.into_optimized())
        .map_err(|e| format!("Nie można wczytać modelu {}: {e}", path.display()))?;
    let outputs =
        model.output_outlets().map_err(|e| e.to_string())?.iter().map(|o| model.outlet_label(*o).unwrap_or("").to_string()).collect();
    let plan = model.into_runnable().map_err(|e| e.to_string())?;
    Ok(Loaded { plan, outputs })
}

fn run(l: &Loaded, input: Tensor) -> Result<Vec<(String, Tensor)>, String> {
    let out = l.plan.run(tvec!(input.into())).map_err(|e| format!("Błąd uruchomienia modelu: {e}"))?;
    Ok(out.into_iter().enumerate().map(|(i, t)| (l.outputs.get(i).cloned().unwrap_or_default(), t.into_tensor())).collect())
}

/// Image → an NCHW f32 tensor in BGR order, values 0..255 (no mean subtraction), as in OpenCV.
fn to_tensor(img: &Img) -> Tensor {
    let (w, h) = (img.w, img.h);
    tract_ndarray::Array4::from_shape_fn((1, 3, h, w), |(_, c, y, x)| img.data[(y * w + x) * 3 + (2 - c)] as f32).into()
}

// ---------- wykrywanie ----------

type DetectorCache = Mutex<HashMap<(usize, usize), std::sync::Arc<Loaded>>>;
static YUNET: OnceLock<DetectorCache> = OnceLock::new();

fn yunet_for(w: usize, h: usize) -> Result<std::sync::Arc<Loaded>, String> {
    let cache = YUNET.get_or_init(|| Mutex::new(HashMap::new()));
    let mut c = cache.lock().unwrap();
    if let Some(m) = c.get(&(w, h)) {
        return Ok(m.clone());
    }
    let path = find_model(YUNET_FILE).ok_or_else(|| format!("Nie znaleziono modelu wykrywania twarzy ({YUNET_FILE})."))?;
    let m = std::sync::Arc::new(load(&path, [1, 3, h, w])?);
    if c.len() > 8 {
        c.clear();
    }
    c.insert((w, h), m.clone());
    Ok(m)
}

/// Detects faces (the longer side scaled to `long_side`; 640 gives BETTER results than 1024 — checked on 255 photos).
pub fn detect(img: &Img, long_side: usize, threshold: f32, nms: f32) -> Result<Vec<Face>, String> {
    if img.w < 32 || img.h < 32 {
        return Ok(Vec::new());
    }
    let k = long_side as f64 / img.w.max(img.h) as f64;
    let w = (((img.w as f64 * k / 32.0).round() as usize) * 32).max(32);
    let h = (((img.h as f64 * k / 32.0).round() as usize) * 32).max(32);
    let small = img.resized(w, h);
    let model = yunet_for(w, h)?;
    let out = run(&model, to_tensor(&small))?;
    let get = |name: &str| {
        out.iter().find(|(n, _)| n == name).map(|(_, t)| t.to_plain_array_view::<f32>().map(|a| a.iter().copied().collect::<Vec<f32>>()))
    };
    let (sx, sy) = (img.w as f32 / w as f32, img.h as f32 / h as f32);
    let mut cands: Vec<Face> = Vec::new();
    for s in [8usize, 16, 32] {
        let (Some(cls), Some(obj), Some(bbox), Some(kps)) =
            (get(&format!("cls_{s}")), get(&format!("obj_{s}")), get(&format!("bbox_{s}")), get(&format!("kps_{s}")))
        else {
            continue;
        };
        let (cls, obj, bbox, kps) = (
            cls.map_err(|e| e.to_string())?,
            obj.map_err(|e| e.to_string())?,
            bbox.map_err(|e| e.to_string())?,
            kps.map_err(|e| e.to_string())?,
        );
        let (cols, rows) = (w / s, h / s);
        for i in 0..rows * cols {
            let conf = (cls[i].clamp(0.0, 1.0) * obj[i].clamp(0.0, 1.0)).sqrt();
            if conf < threshold {
                continue;
            }
            let (col, row) = ((i % cols) as f32, (i / cols) as f32);
            let cx = (col + bbox[i * 4]) * s as f32;
            let cy = (row + bbox[i * 4 + 1]) * s as f32;
            let bw = bbox[i * 4 + 2].exp() * s as f32;
            let bh = bbox[i * 4 + 3].exp() * s as f32;
            let mut lm = [(0f32, 0f32); 5];
            for (p, l) in lm.iter_mut().enumerate() {
                *l = ((col + kps[i * 10 + 2 * p]) * s as f32 * sx, (row + kps[i * 10 + 2 * p + 1]) * s as f32 * sy);
            }
            cands.push(Face {
                x: ((cx - bw / 2.0) * sx).round() as i32,
                y: ((cy - bh / 2.0) * sy).round() as i32,
                w: (bw * sx).round() as i32,
                h: (bh * sy).round() as i32,
                confidence: conf,
                landmarks: lm,
            });
        }
    }
    Ok(nms_filter(cands, nms, img.w as i32, img.h as i32))
}

fn iou(a: &Face, b: &Face) -> f32 {
    let (x1, y1) = (a.x.max(b.x), a.y.max(b.y));
    let (x2, y2) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    let inter = (x2 - x1).max(0) * (y2 - y1).max(0);
    let union = a.w * a.h + b.w * b.h - inter;
    if union <= 0 {
        0.0
    } else {
        inter as f32 / union as f32
    }
}

fn nms_filter(mut v: Vec<Face>, thr: f32, w: i32, h: i32) -> Vec<Face> {
    v.sort_by(|a, b| b.confidence.partial_cmp(&a.confidence).unwrap());
    let mut keep: Vec<Face> = Vec::new();
    for t in v {
        if keep.iter().any(|k| iou(k, &t) > thr) {
            continue;
        }
        let x = t.x.clamp(0, w - 1);
        let y = t.y.clamp(0, h - 1);
        let fw = t.w.clamp(1, w - x);
        let fh = t.h.clamp(1, h - y);
        if fw < 12 || fh < 12 {
            continue;
        }
        keep.push(Face { x, y, w: fw, h: fh, ..t });
    }
    keep.sort_by_key(|f| f.x); // left to right — the way a group photo is read
    keep
}

// ---------- rozpoznawanie ----------

/// ArcFace reference points for a 112×112 crop (in the order of YuNet points).
const TEMPLATE: [(f64, f64); 5] = [(38.2946, 51.6963), (73.5318, 51.5014), (56.0252, 71.7366), (41.5493, 92.3655), (70.7299, 92.2041)];

/// A similarity transform (rotation + uniform scale + translation) fitted by least squares (Umeyama).
fn similarity(src: &[(f64, f64); 5]) -> Option<[f64; 6]> {
    let n = 5.0;
    let (mut mx, mut my, mut tx, mut ty) = (0.0, 0.0, 0.0, 0.0);
    for i in 0..5 {
        mx += src[i].0;
        my += src[i].1;
        tx += TEMPLATE[i].0;
        ty += TEMPLATE[i].1;
    }
    let (mx, my, tx, ty) = (mx / n, my / n, tx / n, ty / n);
    let (mut a, mut b, mut d) = (0.0, 0.0, 0.0);
    for i in 0..5 {
        let (sx, sy) = (src[i].0 - mx, src[i].1 - my);
        let (px, py) = (TEMPLATE[i].0 - tx, TEMPLATE[i].1 - ty);
        a += sx * px + sy * py;
        b += sx * py - sy * px;
        d += sx * sx + sy * sy;
    }
    if d < 1e-9 {
        return None;
    }
    let (c, s) = (a / d, b / d); // c = s·cosθ, s = s·sinθ
                                 // dst = [c -s; s c]·(src - m) + t
    Some([c, -s, tx - (c * mx - s * my), s, c, ty - (s * mx + c * my)])
}

/// The aligned 112×112 crop (also a preview for the user).
pub fn align(img: &Img, landmarks: &[(f32, f32); 5]) -> Img {
    let pts = landmarks.map(|(x, y)| (x as f64, y as f64));
    let m = match similarity(&pts) {
        Some(m) => m,
        None => return img.resized(112, 112),
    };
    // the inverse transform: dst → src
    let det = m[0] * m[4] - m[1] * m[3];
    if det.abs() < 1e-12 {
        return img.resized(112, 112);
    }
    let inv = [m[4] / det, -m[1] / det, 0.0, -m[3] / det, m[0] / det, 0.0];
    let (ix, iy) = (-(inv[0] * m[2] + inv[1] * m[5]), -(inv[3] * m[2] + inv[4] * m[5]));
    let mut out = Img::new(112, 112);
    for v in 0..112usize {
        for u in 0..112usize {
            let (sx, sy) = (inv[0] * u as f64 + inv[1] * v as f64 + ix, inv[3] * u as f64 + inv[4] * v as f64 + iy);
            let px = bilinear(img, sx, sy);
            out.data[(v * 112 + u) * 3..(v * 112 + u) * 3 + 3].copy_from_slice(&px);
        }
    }
    out
}

fn bilinear(img: &Img, x: f64, y: f64) -> [u8; 3] {
    if x < -1.0 || y < -1.0 || x > img.w as f64 || y > img.h as f64 {
        return [0, 0, 0];
    }
    let (x0, y0) = (x.floor(), y.floor());
    let (ax, ay) = (x - x0, y - y0);
    let g = |xx: f64, yy: f64, c: usize| -> f64 {
        let (xi, yi) = (xx as i64, yy as i64);
        if xi < 0 || yi < 0 || xi >= img.w as i64 || yi >= img.h as i64 {
            0.0
        } else {
            img.data[(yi as usize * img.w + xi as usize) * 3 + c] as f64
        }
    };
    let mut o = [0u8; 3];
    for (c, o) in o.iter_mut().enumerate() {
        let v = g(x0, y0, c) * (1.0 - ax) * (1.0 - ay)
            + g(x0 + 1.0, y0, c) * ax * (1.0 - ay)
            + g(x0, y0 + 1.0, c) * (1.0 - ax) * ay
            + g(x0 + 1.0, y0 + 1.0, c) * ax * ay;
        *o = v.round().clamp(0.0, 255.0) as u8;
    }
    o
}

static SFACE: OnceLock<Mutex<Option<std::sync::Arc<Loaded>>>> = OnceLock::new();

/// A face embedding: 128 numbers normalized to length 1 (similarity = dot product).
pub fn embed(img: &Img, landmarks: &[(f32, f32); 5]) -> Result<Vec<f32>, String> {
    let model = {
        let cell = SFACE.get_or_init(|| Mutex::new(None));
        let mut g = cell.lock().unwrap();
        if g.is_none() {
            let path = find_model(SFACE_FILE).ok_or_else(|| format!("Nie znaleziono modelu rozpoznawania twarzy ({SFACE_FILE})."))?;
            *g = Some(std::sync::Arc::new(load(&path, [1, 3, 112, 112])?));
        }
        g.as_ref().unwrap().clone()
    };
    let aligned = align(img, landmarks);
    let out = run(&model, to_tensor(&aligned))?;
    let t = out.into_iter().next().ok_or("Model nie zwrócił wyniku.")?.1;
    let mut v: Vec<f32> = t.to_plain_array_view::<f32>().map_err(|e| e.to_string())?.iter().copied().collect();
    let len = v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>().sqrt();
    if len < 1e-6 {
        return Err("Pusty odcisk.".into());
    }
    v.iter_mut().for_each(|x| *x = (*x as f64 / len) as f32);
    Ok(v)
}

/// The similarity of two embeddings: 1 = identical.
pub fn similarity_of(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b).map(|(x, y)| (*x as f64) * (*y as f64)).sum::<f64>().clamp(-1.0, 1.0) as f32
}

pub fn describe_similarity(sim: f32) -> &'static str {
    if sim >= 0.80 {
        "bardzo podobna"
    } else if sim >= SURE_THRESHOLD {
        "podobna"
    } else if sim >= SUGGEST_THRESHOLD {
        "możliwe"
    } else {
        "słabe"
    }
}

pub fn to_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}
pub fn from_bytes(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wyrownanie_odwzorowuje_punkty_na_wzorzec() {
        // a face rotated by 15°, scale 2×, shifted: the reference points after the transform
        let (c, s) = (15f64.to_radians().cos() * 2.0, 15f64.to_radians().sin() * 2.0);
        let mut src = [(0f32, 0f32); 5];
        for (i, (tx, ty)) in TEMPLATE.iter().enumerate() {
            src[i] = ((c * tx - s * ty + 100.0) as f32, (s * tx + c * ty + 40.0) as f32);
        }
        let m = similarity(&src.map(|(x, y)| (x as f64, y as f64))).unwrap();
        for (i, (tx, ty)) in TEMPLATE.iter().enumerate() {
            let (x, y) = (src[i].0 as f64, src[i].1 as f64);
            let (dx, dy) = (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5]);
            assert!((dx - tx).abs() < 0.05 && (dy - ty).abs() < 0.05, "punkt {i}: ({dx},{dy}) ≠ ({tx},{ty})");
        }
    }

    #[test]
    fn bajty_i_podobienstwo() {
        let v = vec![0.6f32, 0.8, 0.0];
        assert_eq!(from_bytes(&to_bytes(&v)), v);
        assert!((similarity_of(&v, &v) - 1.0).abs() < 1e-6);
        assert_eq!(similarity_of(&v, &[1.0]), 0.0);
        assert_eq!(describe_similarity(0.5), "możliwe");
    }

    #[test]
    fn nms_usuwa_powtorzenia_i_sortuje_od_lewej() {
        let f = |x: i32, c: f32| Face { x, y: 10, w: 40, h: 40, confidence: c, landmarks: [(0.0, 0.0); 5] };
        let out = nms_filter(vec![f(100, 0.9), f(102, 0.8), f(10, 0.7)], 0.3, 400, 300);
        assert_eq!(out.iter().map(|f| f.x).collect::<Vec<_>>(), vec![10, 100]);
    }

    /// Requires the model files (models/ in the root directory); without them the test is skipped.
    #[test]
    fn modele_wczytuja_sie_i_daja_odcisk_o_dlugosci_jeden() {
        if !(detector_available() && recognizer_available()) {
            eprintln!("pominięto: brak modeli");
            return;
        }
        // an image without a face: detection does not error and finds nothing
        let img = Img::filled(320, 240, [120, 130, 140]);
        assert!(detect(&img, 640, 0.6, 0.3).unwrap().is_empty());
        // an embedding for artificial points: length 1, dimension 128
        let lm = [(100.0, 100.0), (140.0, 100.0), (120.0, 125.0), (105.0, 150.0), (135.0, 150.0)];
        let big = Img::filled(256, 256, [90, 100, 110]);
        let e = embed(&big, &lm).unwrap();
        assert_eq!(e.len(), DIM);
        assert!((e.iter().map(|x| x * x).sum::<f32>().sqrt() - 1.0).abs() < 1e-3);
    }
}
