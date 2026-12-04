// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Straightening and cropping a scan (a port of OpenCV-based `AutoStraighten`/`AutoCrop`).
//! THE CAUTION RULE: at the slightest doubt we propose NOTHING — better to suggest nothing than to suggest cropping off part of
//! a photo. First a gate: there must be a UNIFORM scanner background near the edge (otherwise detection fired on already cropped photos —
//! 11 false alarms out of 12 in the first version). The sign of the angle: we return how much to ROTATE (positive = right), i.e. the opposite of
//! the rectangle's skew.

use rayon::prelude::*;

use crate::filters::{close, components, open, Strel};
use crate::img::{Gray, Img};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectRel {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Suggestion {
    /// How much to rotate to make it straight (positive = right, clockwise).
    pub angle_deg: f64,
    /// The crop AFTER straightening, as fractions of width and height (works on both the preview and the original).
    pub crop: RectRel,
    pub kept_percent: f64,
}

impl Suggestion {
    pub fn worth_straightening(&self) -> bool {
        self.angle_deg.abs() >= 0.3
    }
    pub fn worth_cropping(&self) -> bool {
        self.kept_percent <= 97.0
    }
    pub fn anything(&self) -> bool {
        self.worth_straightening() || self.worth_cropping()
    }
}

/// Returns a proposal, or `None` when it cannot be determined safely.
pub fn detect(src: &Img) -> Option<Suggestion> {
    if src.w < 100 || src.h < 100 {
        return None;
    }
    // we compute on a shrunk copy — faster and less sensitive to paper grain
    let work = 1000usize;
    let k = (work as f64 / src.w.max(src.h) as f64).min(1.0);
    let small = if k < 1.0 {
        src.resized(((src.w as f64 * k).round() as usize).max(1), ((src.h as f64 * k).round() as usize).max(1))
    } else {
        src.clone()
    };
    let (sw, sh) = (small.w, small.h);

    let (bg, tol) = background_at_edge(&small)?;
    let mask = photo_mask(&small, bg, tol);
    // the photo must not touch the sheet's edge — otherwise we cannot see its real edge
    if edge_share(&mask) > 0.10 {
        return None;
    }
    let (labels, blobs) = components(&mask);
    let mut order: Vec<usize> = (1..blobs.len()).collect();
    order.sort_by(|a, b| blobs[*b].area.cmp(&blobs[*a].area));
    let largest = *order.first()?;
    // several things on one scan: cropping to one of them would throw out the others — we propose nothing
    if order.len() > 1 && blobs[order[1]].area as f64 > 0.15 * blobs[largest].area as f64 {
        return None;
    }
    // the extreme points in each row of the largest region are enough for the convex hull
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for y in 0..sh {
        let mut lo = None;
        let mut hi = None;
        for x in 0..sw {
            if labels[y * sw + x] as usize == largest {
                if lo.is_none() {
                    lo = Some(x);
                }
                hi = Some(x);
            }
        }
        if let (Some(l), Some(h)) = (lo, hi) {
            pts.push((l as f64, y as f64));
            pts.push((h as f64 + 1.0, y as f64 + 1.0));
            pts.push((l as f64, y as f64 + 1.0));
            pts.push((h as f64 + 1.0, y as f64));
        }
    }
    let hull = convex_hull(pts);
    if hull.len() < 3 {
        return None;
    }
    let rect = min_area_rect(&hull);
    let area = rect.w * rect.h;
    let share = area / (sw as f64 * sh as f64);
    if !(0.15..=0.99).contains(&share) || rect.w < 60.0 || rect.h < 60.0 {
        return None;
    }
    // the rectangle must really be filled
    if polygon_area(&hull) / area < 0.90 {
        return None;
    }
    // the skew reduced to (-45, 45]; we return the OPPOSITE value (how much to rotate)
    let mut tilt = rect.angle_deg;
    while tilt > 45.0 {
        tilt -= 90.0;
    }
    while tilt <= -45.0 {
        tilt += 90.0;
    }
    let mut angle = -tilt;
    // a skew of more than a dozen degrees is more likely a detection error — then we only crop
    if angle.abs() > 12.0 {
        angle = 0.0;
    }
    // where the photo will be AFTER straightening: we rotate its corners the way `rotate_fine` will rotate them
    let (cx, cy) = (sw as f64 / 2.0, sh as f64 / 2.0);
    let rad = angle.to_radians();
    let (cos, sin) = (rad.cos(), rad.sin());
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (px, py) in rect.corners() {
        let (dx, dy) = (px - cx, py - cy);
        let x = cx + dx * cos - dy * sin;
        let y = cy + dx * sin + dy * cos;
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    // an inward margin — so as not to leave a dark edge line or background corners
    let margin = 0.004 * sw.max(sh) as f64;
    min_x += margin;
    min_y += margin;
    max_x -= margin;
    max_y -= margin;
    min_x = min_x.clamp(0.0, sw as f64 - 1.0);
    min_y = min_y.clamp(0.0, sh as f64 - 1.0);
    max_x = max_x.clamp(min_x + 1.0, sw as f64);
    max_y = max_y.clamp(min_y + 1.0, sh as f64);
    let crop = RectRel {
        x: (min_x / sw as f64) as f32,
        y: (min_y / sh as f64) as f32,
        w: ((max_x - min_x) / sw as f64) as f32,
        h: ((max_y - min_y) / sh as f64) as f32,
    };
    if crop.w < 0.2 || crop.h < 0.2 {
        return None;
    }
    Some(Suggestion { angle_deg: angle, crop, kept_percent: crop.w as f64 * crop.h as f64 * 100.0 })
}

/// Is there a uniform background near the edge? Returns (background color, tolerance).
fn background_at_edge(small: &Img) -> Option<([f64; 3], f64)> {
    let (w, h) = (small.w, small.h);
    let t = ((0.015 * w.max(h) as f64) as usize).max(3);
    if t * 3 >= w.min(h) {
        return None;
    }
    let in_frame = |x: usize, y: usize| x < t || y < t || x >= w - t || y >= h - t;
    let mut n = 0f64;
    let mut sum = [0f64; 3];
    for y in 0..h {
        for x in 0..w {
            if in_frame(x, y) {
                let p = small.px(x, y);
                n += 1.0;
                for c in 0..3 {
                    sum[c] += p[c] as f64;
                }
            }
        }
    }
    let mean = [sum[0] / n, sum[1] / n, sum[2] / n];
    let mut var = [0f64; 3];
    for y in 0..h {
        for x in 0..w {
            if in_frame(x, y) {
                let p = small.px(x, y);
                for c in 0..3 {
                    var[c] += (p[c] as f64 - mean[c]).powi(2);
                }
            }
        }
    }
    let max_dev = var.iter().map(|v| (v / n).sqrt()).fold(0.0, f64::max);
    // a scanner background may be slightly noisy, but it must not be a "picture"
    if max_dev > 22.0 {
        return None;
    }
    let tol = (4.0 * max_dev).clamp(26.0, 70.0);
    let mut fits = 0f64;
    for y in 0..h {
        for x in 0..w {
            if in_frame(x, y) && near(small.px(x, y), mean, tol) {
                fits += 1.0;
            }
        }
    }
    (fits / n >= 0.85).then_some((mean, tol))
}

fn near(p: [u8; 3], c: [f64; 3], tol: f64) -> bool {
    (0..3).all(|i| (p[i] as f64) >= c[i] - tol && (p[i] as f64) <= c[i] + tol)
}

/// The mask of the photo itself = everything that is NOT background, after cleaning out small bits.
fn photo_mask(small: &Img, bg: [f64; 3], tol: f64) -> Gray {
    let mut m = Gray::new(small.w, small.h);
    m.data.par_iter_mut().enumerate().for_each(|(i, v)| {
        let p = [small.data[i * 3], small.data[i * 3 + 1], small.data[i * 3 + 2]];
        *v = if near(p, bg, tol) { 0 } else { 255 };
    });
    let r = ((0.006 * small.w.max(small.h) as f64) as usize).max(3);
    let el = Strel::ellipse(r);
    close(&open(&m, &el), &el) // specks and scratches on the glass, then holes in bright parts of the photo
}

fn edge_share(m: &Gray) -> f64 {
    let (w, h) = (m.w, m.h);
    let mut on = 0usize;
    for x in 0..w {
        on += (m.at(x, 0) != 0) as usize + (m.at(x, h - 1) != 0) as usize;
    }
    for y in 0..h {
        on += (m.at(0, y) != 0) as usize + (m.at(w - 1, y) != 0) as usize;
    }
    on as f64 / (2.0 * (w + h) as f64)
}

// ---------- geometria ----------

fn cross(o: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// The convex hull (a monotone chain), points without repeats.
pub fn convex_hull(mut pts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    pts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let mut lower: Vec<(f64, f64)> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<(f64, f64)> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

pub fn polygon_area(p: &[(f64, f64)]) -> f64 {
    let mut s = 0.0;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        s += a.0 * b.1 - b.0 * a.1;
    }
    s.abs() / 2.0
}

#[derive(Clone, Copy, Debug)]
pub struct Rot {
    pub cx: f64,
    pub cy: f64,
    pub w: f64,
    pub h: f64,
    /// the angle of the "w" axis against the X axis in image coordinates (Y down), reduced to (-45, 45]
    pub angle_deg: f64,
}

impl Rot {
    pub fn corners(&self) -> [(f64, f64); 4] {
        let (c, s) = (self.angle_deg.to_radians().cos(), self.angle_deg.to_radians().sin());
        let (ux, uy) = (c, s); // the w axis
        let (vx, vy) = (-s, c); // the h axis
        let (hw, hh) = (self.w / 2.0, self.h / 2.0);
        [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)].map(|(a, b)| (self.cx + a * ux + b * vx, self.cy + a * uy + b * vy))
    }
}

/// The smallest rectangle enclosing the hull (we check the directions of all edges).
pub fn min_area_rect(hull: &[(f64, f64)]) -> Rot {
    let mut best: Option<(f64, Rot)> = None;
    for i in 0..hull.len() {
        let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        if len < 1e-9 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let (vx, vy) = (-uy, ux);
        let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for p in hull {
            let (pu, pv) = (p.0 * ux + p.1 * uy, p.0 * vx + p.1 * vy);
            u0 = u0.min(pu);
            u1 = u1.max(pu);
            v0 = v0.min(pv);
            v1 = v1.max(pv);
        }
        let area = (u1 - u0) * (v1 - v0);
        if best.as_ref().map(|(a, _)| area < *a).unwrap_or(true) {
            let (cu, cv) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
            let (cx, cy) = (cu * ux + cv * vx, cu * uy + cv * vy);
            let mut angle = uy.atan2(ux).to_degrees();
            while angle > 45.0 {
                angle -= 90.0;
            }
            while angle <= -45.0 {
                angle += 90.0;
            }
            // after reducing the angle by ±90° we swap the axes: w ↔ h
            let turned = ((uy.atan2(ux).to_degrees() - angle) / 90.0).round() as i32;
            let (w, h) = if turned % 2 == 0 { (u1 - u0, v1 - v0) } else { (v1 - v0, u1 - u0) };
            best = Some((area, Rot { cx, cy, w, h, angle_deg: angle }));
        }
    }
    best.map(|(_, r)| r).unwrap_or(Rot { cx: 0.0, cy: 0.0, w: 0.0, h: 0.0, angle_deg: 0.0 })
}

// ---------- transforms ----------

/// Rotation by a small angle around the center without changing the canvas size; positive = right; bicubic interpolation, edge replicated.
pub fn rotate_fine(src: &Img, angle_deg: f64) -> Img {
    if angle_deg.abs() < 0.01 {
        return src.clone();
    }
    let (w, h) = (src.w, src.h);
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let rad = angle_deg.to_radians();
    let (cos, sin) = (rad.cos(), rad.sin());
    let mut out = Img::new(w, h);
    out.data.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            // source point = R(-angle)·(output point − center)
            let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
            let sx = cx + dx * cos + dy * sin - 0.5;
            let sy = cy - dx * sin + dy * cos - 0.5;
            let px = cubic_sample(src, sx, sy);
            row[x * 3..x * 3 + 3].copy_from_slice(&px);
        }
    });
    out
}

fn cubic_w(t: f64) -> [f64; 4] {
    // Catmull-Rom (a = -0.5)
    let a = -0.5;
    let w = |x: f64| {
        let x = x.abs();
        if x <= 1.0 {
            (a + 2.0) * x.powi(3) - (a + 3.0) * x * x + 1.0
        } else if x < 2.0 {
            a * x.powi(3) - 5.0 * a * x * x + 8.0 * a * x - 4.0 * a
        } else {
            0.0
        }
    };
    [w(t + 1.0), w(t), w(1.0 - t), w(2.0 - t)]
}

fn cubic_sample(src: &Img, x: f64, y: f64) -> [u8; 3] {
    let (x0, y0) = (x.floor(), y.floor());
    let (wx, wy) = (cubic_w(x - x0), cubic_w(y - y0));
    let mut acc = [0f64; 3];
    for j in 0..4 {
        let yy = (y0 as isize + j as isize - 1).clamp(0, src.h as isize - 1) as usize;
        for i in 0..4 {
            let xx = (x0 as isize + i as isize - 1).clamp(0, src.w as isize - 1) as usize;
            let p = src.px(xx, yy);
            let wgt = wx[i] * wy[j];
            for c in 0..3 {
                acc[c] += wgt * p[c] as f64;
            }
        }
    }
    [acc[0].round().clamp(0.0, 255.0) as u8, acc[1].round().clamp(0.0, 255.0) as u8, acc[2].round().clamp(0.0, 255.0) as u8]
}

/// Cutting out a rectangle given in relative coordinates (0..1).
pub fn crop_relative(src: &Img, r: RectRel) -> Img {
    let x = ((r.x as f64 * src.w as f64).round() as usize).min(src.w - 1);
    let y = ((r.y as f64 * src.h as f64).round() as usize).min(src.h - 1);
    let w = ((r.w as f64 * src.w as f64).round() as usize).clamp(1, src.w - x);
    let h = ((r.h as f64 * src.h as f64).round() as usize).clamp(1, src.h - y);
    src.crop(x, y, w, h)
}

/// Straightening and cropping in one — the order matters (rotation first, then the crop).
pub fn apply(src: &Img, angle_deg: f64, crop: Option<RectRel>) -> Img {
    let straight = rotate_fine(src, angle_deg);
    match crop {
        Some(c) => crop_relative(&straight, c),
        None => straight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scan: a uniform light background with slight noise + a "photo" (texture) rotated by `tilt` degrees (positive = right).
    fn scan(tilt: f64, w: usize, h: usize, photo: (f64, f64, f64, f64)) -> Img {
        let mut img = Img::new(w, h);
        let mut seed = 12345u32;
        let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
        let rad = tilt.to_radians();
        let (c, s) = (rad.cos(), rad.sin());
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = ((seed >> 24) % 5) as i32 - 2;
                // coordinates in the photo's frame (inverse rotation)
                let (dx, dy) = (x as f64 - cx, y as f64 - cy);
                let (u, v) = (dx * c + dy * s, -dx * s + dy * c);
                let inside = u.abs() < photo.2 / 2.0 && v.abs() < photo.3 / 2.0;
                let px = if inside {
                    let t = ((u * 0.3).sin() * 60.0 + (v * 0.2).cos() * 50.0) as i32;
                    [(110 + t).clamp(0, 255) as u8, (80 + t / 2).clamp(0, 255) as u8, (60 + t / 3).clamp(0, 255) as u8]
                } else {
                    [(236 + noise) as u8, (236 + noise) as u8, (230 + noise) as u8]
                };
                img.data[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&px);
            }
        }
        let _ = photo.0 + photo.1;
        img
    }

    #[test]
    fn wykrywa_przekrzywienie_ze_znakiem_i_prostuje() {
        for tilt in [4.0, -4.0, 8.5] {
            let img = scan(tilt, 600, 450, (0.0, 0.0, 380.0, 280.0));
            let sug = detect(&img).unwrap_or_else(|| panic!("brak propozycji dla {tilt}°"));
            // we return how much to ROTATE: opposite to the skew
            assert!((sug.angle_deg + tilt).abs() < 0.8, "kąt {} dla przekrzywienia {tilt}", sug.angle_deg);
            let fixed = apply(&img, sug.angle_deg, Some(sug.crop));
            // after straightening and cropping the edges have almost no background and no photo is cut off
            let (w, h) = (fixed.w as f64, fixed.h as f64);
            assert!((w - 380.0).abs() < 22.0 && (h - 280.0).abs() < 22.0, "kadr {w}×{h}");
            let bg_share = fixed.data.chunks(3).filter(|p| p[0] > 225 && p[1] > 225).count() as f64 / (fixed.w * fixed.h) as f64;
            assert!(bg_share < 0.03, "tło w kadrze: {bg_share}");
        }
    }

    #[test]
    fn zdjecie_juz_przyciete_nie_dostaje_propozycji() {
        // texture across the whole frame, no uniform border
        let img = scan(0.0, 400, 300, (0.0, 0.0, 2000.0, 2000.0));
        assert!(detect(&img).is_none());
    }

    #[test]
    fn dwie_odbitki_na_skanie_nie_dostaja_propozycji() {
        let mut img = Img::filled(700, 400, [236, 236, 230]);
        for (x0, x1) in [(60usize, 300usize), (400, 640)] {
            for y in 50..350 {
                for x in x0..x1 {
                    let t = (((x * 7 + y * 3) % 90) as i32) - 45;
                    img.data[(y * 700 + x) * 3..(y * 700 + x) * 3 + 3].copy_from_slice(&[(110 + t) as u8, (80 + t / 2) as u8, 60]);
                }
            }
        }
        assert!(detect(&img).is_none());
        // and one of those prints on its own gets a proposal (a crop without background)
        let mut one = img.clone();
        for y in 50..350 {
            for x in 400..640 {
                one.data[(y * 700 + x) * 3..(y * 700 + x) * 3 + 3].copy_from_slice(&[236, 236, 230]);
            }
        }
        assert!(detect(&one).is_some());
    }
    #[test]
    fn prostokat_otaczajacy_i_obrot_sa_spojne() {
        let rect = Rot { cx: 100.0, cy: 80.0, w: 60.0, h: 40.0, angle_deg: 10.0 };
        let hull = convex_hull(rect.corners().to_vec());
        let r = min_area_rect(&hull);
        assert!((r.w * r.h - 2400.0).abs() < 1.0);
        assert!((r.angle_deg - 10.0).abs() < 0.01);
        // a rotation by 0 changes nothing, and a rotation by ±10° preserves the image center
        let img = Img::filled(50, 40, [9, 8, 7]);
        assert_eq!(rotate_fine(&img, 0.0), img);
        assert_eq!(rotate_fine(&img, 10.0).px(25, 20), [9, 8, 7]);
    }
}
