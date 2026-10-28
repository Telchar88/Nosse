// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Sprawdzenie zapisu z metadanymi na prawdziwym pliku: meta_check <plik_zrodlowy> <katalog_wyjsciowy>
use std::path::{Path, PathBuf};

use genea_photo_core::exif::*;
use genea_photo_core::{imageio, pipeline, settings::*};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let src = Path::new(&a[1]);
    let before = Exif::from_file(src);
    println!(
        "EXIF źródła: {}",
        before
            .as_ref()
            .map(|e| format!("IFD0 {} wpisów, Exif {}, GPS {}", e.ifd0.len(), e.exif.len(), e.gps.len()))
            .unwrap_or("brak".into())
    );
    let img = imageio::load(src).unwrap().downscaled(800);
    let out = pipeline::apply(&img, &RetouchSettings::built_in()[1], None, &BrushSettings::default(), None).unwrap();
    for ext in ["jpg", "tif"] {
        let t = PathBuf::from(&a[2]).join(format!("meta.{ext}"));
        imageio::save_with_metadata(&out, src, std::slice::from_ref(&t), 92, true, |x| x.set_ascii(TAG_SOFTWARE, "Genea Foto")).unwrap();
        let back = Exif::from_file(&t);
        println!(
            "{ext}: {}",
            back.as_ref()
                .map(|e| format!(
                    "IFD0 {}, Exif {}, GPS {}, software={:?}, orientacja={}",
                    e.ifd0.len(),
                    e.exif.len(),
                    e.gps.len(),
                    e.get_ascii(TAG_SOFTWARE),
                    e.ifd0.iter().any(|x| x.tag == TAG_ORIENTATION)
                ))
                .unwrap_or("BRAK EXIF".into())
        );
        if let (Some(b), Some(n)) = (&before, &back) {
            let keep = |e: &Exif| -> Vec<u16> {
                let mut v: Vec<u16> = e.ifd0.iter().chain(&e.exif).map(|x| x.tag).collect();
                v.sort();
                v
            };
            let lost: Vec<String> =
                keep(&b.sanitized()).into_iter().filter(|t| !keep(n).contains(t)).map(|t| format!("{t:#06x}")).collect();
            println!("   utracone (poza zamierzonymi): {lost:?}");
        }
    }
}
