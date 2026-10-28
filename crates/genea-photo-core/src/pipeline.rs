// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The retouching pipeline — the only place with algorithms. The order of steps is deliberate:
//! brush repair → white balance → auto levels → spots → creases → denoising → microcontrast → brightness/contrast →
//! gray or saturation → sharpening → brush finishing (smooth, lighten, darken).
//! DAMAGE is removed BEFORE denoising (the reverse order blurs a scratch until it can no longer be detected);
//! SHARPENING is always last (otherwise we would sharpen noise and spots).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use rayon::prelude::*;

use crate::clahe::clahe;
use crate::color::{from_hsv, from_lab, gray_to_rgb, to_gray, to_hsv, to_lab};
use crate::filters::{self, filter_blobs, Strel};
use crate::img::{sat, sat64, Gray, Img};
use crate::inpaint;
use crate::nlm;
use crate::settings::{BrushMode, BrushSettings, RetouchSettings};

// SLIDER STRENGTH (set by the user after tests, 2026-08-07): the scale in the window stays 0..100, but its end
// corresponds to a fraction of the former power. Values are continuous (f64), so that 100 slider positions do not collapse into a few dozen.
const MOC_KONTRAST: f64 = 0.20; // ±100 na suwaku = dawne ±20
const CREASE: (f64, f64) = (20.0, 60.0); // slider 1..100 → former 20..60 (a dead bottom: the detector finds nothing below ~30)
const CLARITY: (f64, f64) = (0.0, 30.0);
const DESPECKLE: (f64, f64) = (0.0, 50.0);

fn zakres(suwak: i32, (od, do_gory): (f64, f64)) -> f64 {
    od + suwak as f64 / 100.0 * (do_gory - od)
}

/// Brush masks at the input image's resolution (nonzero = painted).
pub type BrushMasks = HashMap<BrushMode, Gray>;

#[derive(Debug)]
pub struct Cancelled;

pub fn apply(
    src: &Img,
    s: &RetouchSettings,
    brush: Option<&BrushMasks>,
    bs: &BrushSettings,
    cancel: Option<&AtomicBool>,
) -> Result<Img, Cancelled> {
    let mut cur = src.clone();
    let check = || -> Result<(), Cancelled> {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            Err(Cancelled)
        } else {
            Ok(())
        }
    };
    let brush_step = |cur: &mut Img, mode: BrushMode| -> Result<(), Cancelled> {
        check()?;
        if let Some(mask) = brush.and_then(|b| b.get(&mode)) {
            if mask.w == cur.w && mask.h == cur.h && mask.count_nonzero() > 0 {
                *cur = apply_brush(cur, mask, mode, bs.softness, bs.strength);
            }
        }
        Ok(())
    };

    brush_step(&mut cur, BrushMode::Heal)?;
    if s.white_balance {
        check()?;
        cur = white_balance(&cur);
    }
    if s.auto_levels {
        check()?;
        cur = auto_levels(&cur);
    }
    if s.despeckle > 0 {
        check()?;
        cur = despeckle(&cur, zakres(s.despeckle, DESPECKLE));
    }
    if s.crease > 0 {
        check()?;
        cur = remove_creases(&cur, zakres(s.crease, CREASE));
    }
    if s.denoise > 0 {
        check()?;
        cur = denoise(&cur, s.denoise);
    }
    if s.clarity > 0 {
        check()?;
        cur = clarity(&cur, zakres(s.clarity, CLARITY));
    }
    if s.brightness != 0 || s.contrast != 0 {
        check()?;
        cur = brightness_contrast(&cur, s.brightness, s.contrast as f64 * MOC_KONTRAST);
    }
    if s.grayscale {
        check()?;
        cur = gray_to_rgb(&to_gray(&cur));
    } else if s.saturation != 0 {
        check()?;
        cur = saturation(&cur, s.saturation);
    }
    if s.sharpen > 0 {
        check()?;
        cur = sharpen(&cur, s.sharpen, s.sharpen_radius);
    }

    // manual finishing — AFTER sharpening, otherwise sharpening would undo the smoothing
    brush_step(&mut cur, BrushMode::Smooth)?;
    brush_step(&mut cur, BrushMode::Lighten)?;
    brush_step(&mut cur, BrushMode::Darken)?;
    Ok(cur)
}

// ---------- brush ----------

/// One brush mode: compute the "after" image, blend it into the original according to a BLURRED mask (a soft edge).
pub fn apply_brush(src: &Img, mask: &Gray, mode: BrushMode, softness: i32, strength: i32) -> Img {
    let k = 1 + 2 * ((softness as f64 / 100.0 * 15.0).round() as usize);
    let feather: Vec<f32> = if k > 1 {
        let ker = filters::gauss_kernel(k, 0.0);
        filters::gauss_f32(&mask.data.iter().map(|&v| v as f32).collect::<Vec<_>>(), mask.w, mask.h, &ker)
            .into_iter()
            .map(|v| v.round().clamp(0.0, 255.0))
            .collect()
    } else {
        mask.data.iter().map(|&v| v as f32).collect()
    };
    let effect = match mode {
        BrushMode::Heal => {
            // inpaint needs a binary mask — we take the version from before the blur
            let bin = Gray { w: mask.w, h: mask.h, data: mask.data.iter().map(|&v| if v > 127 { 255 } else { 0 }).collect() };
            inpaint::telea(src, &bin, 5)
        }
        BrushMode::Smooth => filters::bilateral(src, 9, 60.0, 60.0),
        BrushMode::Lighten => map_linear(src, 0.6, 102.0),
        BrushMode::Darken => map_linear(src, 0.65, 0.0),
    };
    let st = strength as f32 / 100.0 / 255.0;
    let mut out = Img::new(src.w, src.h);
    out.data.par_chunks_mut(3).enumerate().for_each(|(i, px)| {
        let a = feather[i] * st;
        for c in 0..3 {
            let s = src.data[i * 3 + c] as f32;
            let e = effect.data[i * 3 + c] as f32;
            px[c] = (s + (e - s) * a).clamp(0.0, 255.0) as u8; // like convertTo without rounding (truncation)
        }
    });
    out
}

fn map_linear(src: &Img, a: f64, b: f64) -> Img {
    Img { w: src.w, h: src.h, data: src.data.par_iter().map(|&v| sat64(v as f64 * a + b)).collect() }
}

// ---------- tonacja ----------

/// Histogram stretch: the darkest 0.5% → black, the brightest 0.5% → white.
pub fn auto_levels(src: &Img) -> Img {
    let gray = to_gray(src);
    let mut hist = [0f64; 256];
    for &v in &gray.data {
        hist[v as usize] += 1.0;
    }
    let cut = (gray.w * gray.h) as f64 * 0.005;
    let (mut lo, mut hi) = (0usize, 255usize);
    let mut acc = 0.0;
    for (i, &c) in hist.iter().enumerate() {
        acc += c;
        if acc > cut {
            lo = i;
            break;
        }
    }
    acc = 0.0;
    for i in (0..256).rev() {
        acc += hist[i];
        if acc > cut {
            hi = i;
            break;
        }
    }
    if hi < lo + 10 {
        return src.clone(); // the image already uses the full range
    }
    let alpha = 255.0 / (hi - lo) as f64;
    let beta = -(lo as f64) * alpha;
    map_linear(src, alpha, beta)
}

/// "Gray world" white balance: equalizes the channel means.
pub fn white_balance(src: &Img) -> Img {
    let n = (src.w * src.h) as f64;
    let mut sum = [0f64; 3];
    for p in src.data.chunks(3) {
        for c in 0..3 {
            sum[c] += p[c] as f64;
        }
    }
    let mean = [sum[0] / n, sum[1] / n, sum[2] / n];
    let target = (mean[0] + mean[1] + mean[2]) / 3.0;
    if target < 1.0 {
        return src.clone();
    }
    let k: Vec<f64> = mean.iter().map(|&m| if m < 1.0 { 1.0 } else { (target / m).clamp(0.5, 2.0) }).collect();
    let mut out = src.clone();
    out.data.par_chunks_mut(3).for_each(|p| {
        for c in 0..3 {
            p[c] = sat64(p[c] as f64 * k[c]);
        }
    });
    out
}

/// Microcontrast (CLAHE) on the luminance channel — colors stay untouched.
pub fn clarity(src: &Img, value: f64) -> Img {
    let [l, a, b] = to_lab(src);
    let l2 = clahe(&l, 1.0 + value / 100.0 * 3.0, 8);
    from_lab(&l2, &a, &b)
}

pub fn brightness_contrast(src: &Img, brightness: i32, contrast: f64) -> Img {
    let a = 1.0 + contrast / 100.0;
    let b = brightness as f64 * 1.28;
    // rotation around gray 128, so that contrast does not darken the whole photo
    map_linear(src, a, 128.0 - 128.0 * a + b)
}

pub fn saturation(src: &Img, value: i32) -> Img {
    let [h, s, v] = to_hsv(src);
    let k = 1.0 + value as f32 / 100.0;
    let s2 = Gray { w: s.w, h: s.h, data: s.data.iter().map(|&x| sat(x as f32 * k)).collect() };
    from_hsv(&h, &s2, &v)
}

// ---------- czyszczenie ----------

/// Odszumianie non-local means: h = 1..12.
pub fn denoise(src: &Img, value: i32) -> Img {
    let h = (1.0 + value as f64 / 100.0 * 11.0) as f32;
    nlm::denoise_colored(src, h, 7, 15)
}

/// Spots, dust, dirt: points that stand out from their surroundings (a difference against the median), filtered by SIZE
/// (so as not to paint over eyes or buttons), then inpaint.
pub fn despeckle(src: &Img, value: f64) -> Img {
    let gray = to_gray(src);
    let med = filters::median(&gray, 2);
    let thr = 45.0 - value * 0.32; // 45 (cautious) .. 13 (aggressive)
    let mask = Gray {
        w: gray.w,
        h: gray.h,
        data: gray.data.iter().zip(&med.data).map(|(&a, &b)| if (a as i32 - b as i32).abs() as f64 > thr { 255 } else { 0 }).collect(),
    };
    let max_area = (25.0 + value * 1.5) as usize;
    let max_dim = (9.0 + value * 0.16) as usize;
    let filtered = filter_blobs(&mask, |b| b.area <= max_area && b.long_side() <= max_dim);
    let grown = filters::dilate(&filtered, &Strel::ellipse(3));
    inpaint::telea(src, &grown, 3)
}

/// Creases, scratches, cracks: long thin traces lighter or darker than the background (top-hat / black-hat),
/// filtered by ELONGATION, then inpaint. Elongation must NOT be computed from the bounding rectangle's proportions —
/// for a SLANTED scratch it is almost square (see `Blob::length`).
pub fn remove_creases(src: &Img, value: f64) -> Img {
    let gray = to_gray(src);
    let el = Strel::ellipse(9);
    let black = {
        let c = filters::close(&gray, &el);
        Gray { w: gray.w, h: gray.h, data: c.data.iter().zip(&gray.data).map(|(&a, &b)| a.saturating_sub(b)).collect() }
    };
    let top = {
        let o = filters::open(&gray, &el);
        Gray { w: gray.w, h: gray.h, data: gray.data.iter().zip(&o.data).map(|(&a, &b)| a.saturating_sub(b)).collect() }
    };
    let thr = 50.0 - value * 0.35; // 50 .. 15
    let mask = Gray {
        w: gray.w,
        h: gray.h,
        data: black.data.iter().zip(&top.data).map(|(&a, &b)| if a.max(b) as f64 > thr { 255 } else { 0 }).collect(),
    };
    // we join broken fragments of a scratch into a whole
    let mask = filters::close(&mask, &Strel::ellipse(5));
    let long_side = src.w.max(src.h) as f64;
    let min_len = (long_side * (0.10 - value * 0.0008)).max(30.0); // 10% → 2% boku
    let max_thick = 4.0 + value * 0.06; // 4 → 10 px
    let filtered = filter_blobs(&mask, |b| b.length() >= min_len && b.thickness() <= max_thick);
    let grown = filters::dilate(&filtered, &Strel::ellipse(3));
    inpaint::telea(src, &grown, 5)
}

// ---------- sharpness ----------

/// The unsharp mask: original + (original − blur).
pub fn sharpen(src: &Img, value: i32, radius: i32) -> Img {
    let sigma = (radius as f64 / 5.0).max(0.3);
    let amount = value as f64 / 100.0 * 1.5;
    let ksize = filters::gauss_ksize_for_sigma(sigma);
    let kernel = filters::gauss_kernel(ksize, sigma);
    let blur = filters::gauss_rgb_f32(src, &kernel);
    let mut out = src.clone();
    out.data.par_chunks_mut(3).enumerate().for_each(|(i, p)| {
        for c in 0..3 {
            let b = blur[c][i].round() as f64; // OpenCV blurs to u8 before weighting
            p[c] = sat64(p[c] as f64 * (1.0 + amount) + b * -amount);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Img {
        // a smooth gradient + a dark spot + a long bright scratch along the diagonal
        let (w, h) = (200, 150);
        let mut img = Img::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let v = (60 + (x as f64 * 0.5) as usize + y / 3) as u8;
                img.data[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[v, v, v]);
            }
        }
        img
    }

    #[test]
    fn neutralne_ustawienia_niczego_nie_zmieniaja() {
        let img = scene();
        let out = apply(&img, &RetouchSettings::default(), None, &BrushSettings::default(), None).unwrap();
        assert_eq!(out, img);
        assert!(RetouchSettings::default().is_neutral());
    }

    #[test]
    fn plamki_znikaja_a_duze_elementy_zostaja() {
        let mut img = scene();
        let clean = img.clone();
        for (x, y) in [(50usize, 40usize), (51, 40), (50, 41), (51, 41)] {
            img.data[(y * 200 + x) * 3..(y * 200 + x) * 3 + 3].copy_from_slice(&[255, 255, 255]);
            // plamka 2x2
        }
        // a large bright rectangle (e.g. a window) — is NOT a spot
        for y in 90..110 {
            for x in 120..150 {
                img.data[(y * 200 + x) * 3..(y * 200 + x) * 3 + 3].copy_from_slice(&[250, 250, 250]);
            }
        }
        let out = despeckle(&img, 50.0);
        let diff = |a: &Img, b: &Img, x: usize, y: usize| (a.px(x, y)[0] as i32 - b.px(x, y)[0] as i32).abs();
        assert!(diff(&out, &clean, 50, 40) <= 6, "plamka została: {}", diff(&out, &clean, 50, 40));
        assert_eq!(out.px(135, 100), [250, 250, 250]);
    }

    #[test]
    fn rysa_skosna_jest_usuwana_a_krotki_napis_zostaje() {
        let (w, h) = (300usize, 200usize);
        let mut img = Img::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let v = (100 + x / 10 + y / 10) as u8;
                img.data[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[v, v, v]);
            }
        }
        let clean = img.clone();
        // a slanted bright scratch across most of the frame
        for i in 0..260usize {
            let (x, y) = (20 + i, 10 + i * 170 / 260);
            for d in 0..2 {
                if x + d < w {
                    img.data[(y * w + x + d) * 3..(y * w + x + d) * 3 + 3].copy_from_slice(&[235, 235, 235]);
                }
            }
        }
        // a short thin stroke (a letter) — it must stay
        for y in 150..165 {
            img.data[(y * w + 40) * 3..(y * w + 40) * 3 + 3].copy_from_slice(&[10, 10, 10]);
        }
        let out = remove_creases(&img, 80.0);
        let probe = (20 + 130, 10 + 130 * 170 / 260);
        let before = (img.px(probe.0, probe.1)[0] as i32 - clean.px(probe.0, probe.1)[0] as i32).abs();
        let after = (out.px(probe.0, probe.1)[0] as i32 - clean.px(probe.0, probe.1)[0] as i32).abs();
        assert!(after * 3 < before, "rysa nie zniknęła: {before} -> {after}");
        assert_eq!(out.px(40, 157), [10, 10, 10], "krótka kreska została zamalowana");
    }

    #[test]
    fn kolejnosc_i_efekt_podstawowych_krokow() {
        let img = scene();
        let bright = brightness_contrast(&img, 50, 0.0);
        assert!(bright.px(10, 10)[0] > img.px(10, 10)[0]);
        let gray = apply(&img, &RetouchSettings { grayscale: true, ..Default::default() }, None, &BrushSettings::default(), None).unwrap();
        assert!(gray.data.chunks(3).all(|p| p[0] == p[1] && p[1] == p[2]));
        let levels = auto_levels(&scene());
        let (mn, mx) = (levels.data.iter().min().unwrap(), levels.data.iter().max().unwrap());
        assert!(*mx as i32 - *mn as i32 > 200, "{mn}..{mx}");
        let sharp = sharpen(&img, 80, 5);
        assert_eq!((sharp.w, sharp.h), (img.w, img.h));
    }

    #[test]
    fn pedzel_naprawy_zamalowuje_tylko_zaznaczone() {
        let mut img = scene();
        let clean = img.clone();
        for y in 60..70 {
            for x in 80..90 {
                img.data[(y * 200 + x) * 3..(y * 200 + x) * 3 + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        let mut mask = Gray::new(200, 150);
        for y in 58..72 {
            for x in 78..92 {
                mask.data[y * 200 + x] = 255;
            }
        }
        let mut masks = BrushMasks::new();
        masks.insert(BrushMode::Heal, mask);
        let out =
            apply(&img, &RetouchSettings::default(), Some(&masks), &BrushSettings { size: 20, softness: 0, strength: 100 }, None).unwrap();
        let err = (out.px(85, 65)[0] as i32 - clean.px(85, 65)[0] as i32).abs();
        assert!(err <= 12, "{err}");
        assert_eq!(out.px(10, 10), img.px(10, 10));
    }

    #[test]
    fn anulowanie_przerywa_przetwarzanie() {
        let flag = AtomicBool::new(true);
        let r = apply(&scene(), &RetouchSettings { denoise: 50, ..Default::default() }, None, &BrushSettings::default(), Some(&flag));
        assert!(r.is_err());
    }
}
