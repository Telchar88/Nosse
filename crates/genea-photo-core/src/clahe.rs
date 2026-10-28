// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! CLAHE (adaptacyjne wyrównanie histogramu z ograniczeniem kontrastu) — odpowiednik `createCLAHE(clip, 8×8)` OpenCV.

use rayon::prelude::*;

use crate::img::{reflect101, Gray};

pub fn clahe(src: &Gray, clip_limit: f64, tiles: usize) -> Gray {
    let (w, h) = (src.w, src.h);
    // uzupełnienie do wielokrotności liczby kafelków (odbicie od brzegu)
    let pw = w.div_ceil(tiles) * tiles;
    let ph = h.div_ceil(tiles) * tiles;
    let padded: Vec<u8> = if (pw, ph) == (w, h) {
        src.data.clone()
    } else {
        let mut p = vec![0u8; pw * ph];
        for y in 0..ph {
            let sy = reflect101(y as isize, h);
            for x in 0..pw {
                p[y * pw + x] = src.data[sy * w + reflect101(x as isize, w)];
            }
        }
        p
    };
    let (tw, th) = (pw / tiles, ph / tiles);
    let area = (tw * th) as f64;
    let clip = ((clip_limit * area / 256.0).max(1.0)) as u32;
    let scale = 255.0 / area;

    // tablice przejścia dla każdego kafelka
    let luts: Vec<[u8; 256]> = (0..tiles * tiles)
        .into_par_iter()
        .map(|t| {
            let (tx, ty) = (t % tiles, t / tiles);
            let mut hist = [0u32; 256];
            for y in ty * th..(ty + 1) * th {
                for x in tx * tw..(tx + 1) * tw {
                    hist[padded[y * pw + x] as usize] += 1;
                }
            }
            if clip > 0 {
                let mut clipped = 0u32;
                for b in hist.iter_mut() {
                    if *b > clip {
                        clipped += *b - clip;
                        *b = clip;
                    }
                }
                let batch = clipped / 256;
                let mut residual = clipped - batch * 256;
                for b in hist.iter_mut() {
                    *b += batch;
                }
                if residual > 0 {
                    let step = (256 / residual).max(1) as usize;
                    let mut i = 0;
                    while i < 256 && residual > 0 {
                        hist[i] += 1;
                        residual -= 1;
                        i += step;
                    }
                }
            }
            let mut lut = [0u8; 256];
            let mut sum = 0u32;
            for i in 0..256 {
                sum += hist[i];
                lut[i] = (sum as f64 * scale).round().clamp(0.0, 255.0) as u8;
            }
            lut
        })
        .collect();

    let mut out = Gray::new(w, h);
    let (inv_tw, inv_th) = (1.0 / tw as f32, 1.0 / th as f32);
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let tyf = y as f32 * inv_th - 0.5;
        let ty1 = tyf.floor() as isize;
        let ya = tyf - ty1 as f32;
        let (ty1, ty2) = (ty1.max(0) as usize, ((ty1 + 1) as usize).min(tiles - 1));
        for x in 0..w {
            let txf = x as f32 * inv_tw - 0.5;
            let tx1 = txf.floor() as isize;
            let xa = txf - tx1 as f32;
            let (tx1, tx2) = (tx1.max(0) as usize, ((tx1 + 1) as usize).min(tiles - 1));
            let v = src.data[y * w + x] as usize;
            let l = |tx: usize, ty: usize| luts[ty * tiles + tx][v] as f32;
            let r = (l(tx1, ty1) * (1.0 - xa) + l(tx2, ty1) * xa) * (1.0 - ya) + (l(tx1, ty2) * (1.0 - xa) + l(tx2, ty2) * xa) * ya;
            row[x] = r.round().clamp(0.0, 255.0) as u8;
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn niski_kontrast_zostaje_rozciagniety() {
        let mut g = Gray::new(64, 64);
        for i in 0..64 * 64 {
            g.data[i] = 100 + ((i * 7) % 20) as u8; // wąski zakres 100..119
        }
        let out = clahe(&g, 4.0, 8);
        let (mn, mx) = (out.data.iter().min().unwrap(), out.data.iter().max().unwrap());
        assert!(*mx as i32 - *mn as i32 > 60, "{mn}..{mx}");
    }

    #[test]
    fn dziala_na_rozmiarze_niepodzielnym_przez_osiem() {
        let g = Gray { w: 37, h: 29, data: (0..37 * 29).map(|i| (i % 251) as u8).collect() };
        let out = clahe(&g, 2.0, 8);
        assert_eq!((out.w, out.h), (37, 29));
    }
}
