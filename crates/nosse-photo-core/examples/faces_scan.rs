// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! A directory survey: how many photos have faces (YuNet). faces_scan <dir> [draw_file_name.jpg output.jpg]
use nosse_photo_core::{faces, imageio, Img};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() >= 4 {
        let img = imageio::load(Path::new(&a[1]).join(&a[2]).as_path()).unwrap();
        let found = faces::detect(&img, 640, 0.6, 0.3).unwrap();
        let mut out = img.clone();
        for f in &found {
            let (x0, y0, x1, y1) =
                (f.x.max(0) as usize, f.y.max(0) as usize, ((f.x + f.w) as usize).min(img.w - 1), ((f.y + f.h) as usize).min(img.h - 1));
            let t = (img.w / 400).max(2);
            for d in 0..t {
                for x in x0..=x1 {
                    for y in [y0 + d, y1.saturating_sub(d)] {
                        if y < img.h {
                            out.data[(y * img.w + x) * 3..(y * img.w + x) * 3 + 3].copy_from_slice(&[255, 120, 0]);
                        }
                    }
                }
                for y in y0..=y1 {
                    for x in [x0 + d, x1.saturating_sub(d)] {
                        if x < img.w {
                            out.data[(y * img.w + x) * 3..(y * img.w + x) * 3 + 3].copy_from_slice(&[255, 120, 0]);
                        }
                    }
                }
            }
            for (px, py) in f.landmarks {
                let (px, py) = (px as i32, py as i32);
                for dy in -2..=2 {
                    for dx in -2..=2 {
                        let (x, y) = ((px + dx) as usize, (py + dy) as usize);
                        if x < img.w && y < img.h {
                            out.data[(y * img.w + x) * 3..(y * img.w + x) * 3 + 3].copy_from_slice(&[0, 255, 0]);
                        }
                    }
                }
            }
        }
        imageio::save(&out.downscaled(1600), Path::new(&a[3]), 88, false).unwrap();
        println!("twarzy: {}", found.len());
        // embeddings of the first face and a comparison with all the others
        let embs: Vec<Vec<f32>> = found.iter().filter_map(|f| faces::embed(&img, &f.landmarks).ok()).collect();
        if embs.len() > 1 {
            println!("podobieństwo 0↔1: {:.2}", faces::similarity_of(&embs[0], &embs[1]));
        }
        return;
    }
    let dir = &a[1];
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| imageio::is_image_path(p)).collect();
    files.sort();
    let (mut n, mut with, mut total) = (0, 0, 0);
    let t = std::time::Instant::now();
    for p in files {
        let Ok(img): Result<Img, _> = imageio::load(&p) else { continue };
        n += 1;
        let found = faces::detect(&img, 640, 0.6, 0.3).unwrap();
        if !found.is_empty() {
            with += 1;
            total += found.len();
        }
    }
    println!("zdjęć {n}, z twarzą {with}, twarzy {total}, czas {:.1}s", t.elapsed().as_secs_f64());
}
