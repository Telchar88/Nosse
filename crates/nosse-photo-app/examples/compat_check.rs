// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Embedding compatibility: compares embeddings computed by Nosse Foto (tract) with embeddings stored in the database by the earlier version (OpenCV).
//! compat_check <copy.sqlite> [max_rows]  — the database READ-ONLY (a copy), photo files only read.
use std::path::Path;

use nosse_db::Db;
use nosse_photo_core::{faces, imageio};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let db = Db::open(Path::new(&a[1])).unwrap();
    let max: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(40);
    let rows = db.list_face_embeddings(Some(faces::MODEL_NAME)).unwrap();
    let rows: Vec<_> = rows.into_iter().filter(|r| !r.is_negative && Path::new(&r.source_file).is_file()).collect();
    let raw = db.raw_rows("face_embeddings").unwrap();
    let mut sims = Vec::new();
    let mut cross_same = Vec::new();
    let mut cross_diff = Vec::new();
    let mut cache: std::collections::HashMap<String, (nosse_photo_core::Img, Vec<faces::Face>)> = Default::default();
    for r in rows.iter().take(max) {
        let bx: Vec<f64> = raw
            .iter()
            .find(|x| x.id == r.id)
            .and_then(|x| x.fields["face_box"].clone())
            .unwrap_or_default()
            .split(',')
            .filter_map(|s| s.parse().ok())
            .collect();
        if bx.len() != 4 {
            continue;
        }
        if !cache.contains_key(&r.source_file) {
            let Ok(img) = imageio::load(Path::new(&r.source_file)) else { continue };
            let found = faces::detect(&img, 640, 0.6, 0.3).unwrap();
            cache.insert(r.source_file.clone(), (img, found));
        }
        let (img, found) = &cache[&r.source_file];
        // the earlier version stored the box in preview coordinates (longer side ≤ 1800)
        let k = (1800.0 / img.w.max(img.h) as f64).min(1.0);
        let (ex, ey, ew, eh) = (bx[0] / k, bx[1] / k, bx[2] / k, bx[3] / k);
        let best = found
            .iter()
            .map(|f| {
                let (x1, y1) = (ex.max(f.x as f64), ey.max(f.y as f64));
                let (x2, y2) = ((ex + ew).min((f.x + f.w) as f64), (ey + eh).min((f.y + f.h) as f64));
                let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
                (inter / (ew * eh + (f.w * f.h) as f64 - inter), f)
            })
            .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let Some((iou, f)) = best else { continue };
        if iou < 0.4 {
            continue;
        }
        let e = faces::embed(img, &f.landmarks).unwrap();
        sims.push(faces::similarity_of(&e, &r.vector));
        // the Rust embedding vs. other embeddings of the SAME person and of OTHER people stored in the database
        for o in rows.iter().filter(|o| o.id != r.id) {
            let s = faces::similarity_of(&e, &o.vector);
            if o.person_id == r.person_id {
                cross_same.push(s)
            } else {
                cross_diff.push(s)
            }
        }
    }
    let mut sorted = sims.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("rozkład (posortowane): {:?}", sorted.iter().map(|s| (s * 100.0).round() / 100.0).collect::<Vec<_>>());
    let avg = |v: &Vec<f32>| if v.is_empty() { 0.0 } else { v.iter().sum::<f32>() / v.len() as f32 };
    println!(
        "porównano {} twarzy; podobieństwo własnego odcisku do zapisanego przez C#: średnia {:.3}, min {:.3}",
        sims.len(),
        avg(&sims),
        sims.iter().cloned().fold(1.0, f32::min)
    );
    println!(
        "ta sama osoba (inne odciski): średnia {:.2} ({} par); inne osoby: średnia {:.2} ({} par)",
        avg(&cross_same),
        cross_same.len(),
        avg(&cross_diff),
        cross_diff.len()
    );
}
