// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! A directory survey: how many photos get a straightening/crop proposal. straighten_scan <dir>
use genea_photo_core::{imageio, straighten};

fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| imageio::is_image_path(p)).collect();
    files.sort();
    let (mut n, mut hits) = (0, 0);
    let t = std::time::Instant::now();
    for p in files {
        let Ok(img) = imageio::load(&p) else { continue };
        n += 1;
        if let Some(s) = straighten::detect(&img) {
            if s.anything() {
                hits += 1;
                println!("{:<28} kąt {:+.1}°, zostaje {:.0}%", p.file_name().unwrap().to_string_lossy(), s.angle_deg, s.kept_percent);
            }
        }
    }
    println!("przejrzano {n}, propozycje: {hits}, czas {:.1}s", t.elapsed().as_secs_f64());
}
