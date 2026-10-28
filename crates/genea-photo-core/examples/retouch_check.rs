// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Sprawdzenie potoku na prawdziwym zdjęciu: retouch_check <plik> <katalog_wyjściowy> [maks_bok]
//! Dla każdego presetu zapisuje zestawienie „przed | po” i wypisuje czasy. Źródło jest tylko czytane.
use std::path::Path;
use std::time::Instant;

use genea_photo_core::{imageio, pipeline, settings::*, Img};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let src = imageio::load(Path::new(&a[1])).expect("odczyt");
    let max_side: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1800);
    let prev = src.downscaled(max_side);
    println!("źródło {}×{}, podgląd {}×{}", src.w, src.h, prev.w, prev.h);
    std::fs::create_dir_all(&a[2]).unwrap();
    for (n, preset) in RetouchSettings::built_in().into_iter().enumerate().skip(1) {
        let t = Instant::now();
        let out = pipeline::apply(&prev, &preset, None, &BrushSettings::default(), None).unwrap();
        println!("{:<24} {:>6.0} ms", preset.name, t.elapsed().as_secs_f64() * 1000.0);
        let half = |i: &Img| i.downscaled(800);
        let (l, r) = (half(&prev), half(&out));
        let mut m = Img::new(l.w + r.w + 6, l.h.max(r.h));
        for y in 0..m.h {
            for x in 0..m.w {
                let px = if x < l.w {
                    if y < l.h {
                        l.px(x, y)
                    } else {
                        [0, 0, 0]
                    }
                } else if x >= l.w + 6 && y < r.h {
                    r.px(x - l.w - 6, y)
                } else {
                    [255, 0, 255]
                };
                m.data[(y * m.w + x) * 3..(y * m.w + x) * 3 + 3].copy_from_slice(&px);
            }
        }
        imageio::save(&m, &Path::new(&a[2]).join(format!("preset_{n}.jpg")), 88, true).unwrap();
    }
}
