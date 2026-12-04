// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Filters: median, Gaussian, bilateral, morphology (an elliptical element as in OpenCV), connected regions.

use rayon::prelude::*;

use crate::img::{reflect101, sat, Gray, Img};

// ---------- mediana ----------

/// Mediana kwadratowa o boku `2*r+1` (brzeg: powielenie skrajnych pikseli, jak `medianBlur`).
pub fn median(src: &Gray, r: usize) -> Gray {
    let (w, h) = (src.w, src.h);
    let mut out = Gray::new(w, h);
    let side = 2 * r + 1;
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let mut buf = vec![0u8; side * side];
        for x in 0..w {
            let mut n = 0;
            for dy in 0..side {
                let yy = (y as isize + dy as isize - r as isize).clamp(0, h as isize - 1) as usize;
                for dx in 0..side {
                    let xx = (x as isize + dx as isize - r as isize).clamp(0, w as isize - 1) as usize;
                    buf[n] = src.data[yy * w + xx];
                    n += 1;
                }
            }
            let mid = n / 2;
            row[x] = *buf[..n].select_nth_unstable(mid).1;
        }
    });
    out
}

// ---------- Gauss ----------

/// A Gaussian kernel like `getGaussianKernel`; for `sigma <= 0` sigma follows from the window size.
pub fn gauss_kernel(ksize: usize, sigma: f64) -> Vec<f32> {
    let sigma = if sigma > 0.0 { sigma } else { 0.3 * ((ksize as f64 - 1.0) * 0.5 - 1.0) + 0.8 };
    let c = (ksize as f64 - 1.0) / 2.0;
    let mut k: Vec<f64> = (0..ksize).map(|i| (-((i as f64 - c).powi(2)) / (2.0 * sigma * sigma)).exp()).collect();
    let s: f64 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= s);
    k.into_iter().map(|v| v as f32).collect()
}

/// The window size for a given sigma (as OpenCV for 8-bit images): `round(sigma*6+1)` rounded to odd.
pub fn gauss_ksize_for_sigma(sigma: f64) -> usize {
    (((sigma * 6.0 + 1.0).round() as usize) | 1).max(1)
}

/// Blurring a floating-point plane (separable, reflect101 border).
pub fn gauss_f32(src: &[f32], w: usize, h: usize, kernel: &[f32]) -> Vec<f32> {
    let r = kernel.len() / 2;
    let mut tmp = vec![0f32; w * h];
    tmp.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let line = &src[y * w..(y + 1) * w];
        for x in 0..w {
            let mut acc = 0.0;
            for (i, k) in kernel.iter().enumerate() {
                acc += k * line[reflect101(x as isize + i as isize - r as isize, w)];
            }
            row[x] = acc;
        }
    });
    let mut out = vec![0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (i, k) in kernel.iter().enumerate() {
            let yy = reflect101(y as isize + i as isize - r as isize, h);
            let line = &tmp[yy * w..(yy + 1) * w];
            for x in 0..w {
                row[x] += k * line[x];
            }
        }
    });
    out
}

/// Blurring an RGB image; the result as f32 (no rounding), three planes.
pub fn gauss_rgb_f32(img: &Img, kernel: &[f32]) -> [Vec<f32>; 3] {
    let planes = img.split();
    let f = |g: &Gray| gauss_f32(&g.data.iter().map(|&v| v as f32).collect::<Vec<_>>(), g.w, g.h, kernel);
    [f(&planes[0]), f(&planes[1]), f(&planes[2])]
}

pub fn gauss_gray(src: &Gray, ksize: usize, sigma: f64) -> Gray {
    let k = gauss_kernel(ksize, sigma);
    let f: Vec<f32> = src.data.iter().map(|&v| v as f32).collect();
    let o = gauss_f32(&f, src.w, src.h, &k);
    Gray { w: src.w, h: src.h, data: o.into_iter().map(sat).collect() }
}

// ---------- filtr dwustronny ----------

/// `bilateralFilter(src, d, sigmaColor, sigmaSpace)` for RGB: color distance = the sum of |Δ| over channels (L1), as in OpenCV.
pub fn bilateral(src: &Img, d: usize, sigma_color: f64, sigma_space: f64) -> Img {
    let radius = (d / 2) as isize;
    let (w, h) = (src.w, src.h);
    let color_coeff = -0.5 / (sigma_color * sigma_color);
    let space_coeff = -0.5 / (sigma_space * sigma_space);
    let color_w: Vec<f32> = (0..766).map(|i| ((i * i) as f64 * color_coeff).exp() as f32).collect();
    let mut taps: Vec<(isize, isize, f32)> = Vec::new();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let r = ((dx * dx + dy * dy) as f64).sqrt();
            if r > radius as f64 {
                continue;
            }
            taps.push((dx, dy, ((dx * dx + dy * dy) as f64 * space_coeff).exp() as f32));
        }
    }
    let mut out = Img::new(w, h);
    out.data.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let c = src.px(x, y);
            let mut sum = [0f32; 3];
            let mut norm = 0f32;
            for &(dx, dy, sw) in &taps {
                let xx = reflect101(x as isize + dx, w);
                let yy = reflect101(y as isize + dy, h);
                let p = src.px(xx, yy);
                let dist = (p[0] as i32 - c[0] as i32).unsigned_abs()
                    + (p[1] as i32 - c[1] as i32).unsigned_abs()
                    + (p[2] as i32 - c[2] as i32).unsigned_abs();
                let wgt = sw * color_w[dist as usize];
                sum[0] += wgt * p[0] as f32;
                sum[1] += wgt * p[1] as f32;
                sum[2] += wgt * p[2] as f32;
                norm += wgt;
            }
            for k in 0..3 {
                row[x * 3 + k] = sat(sum[k] / norm);
            }
        }
    });
    out
}

// ---------- morfologia ----------

/// The structuring element: for each row an interval `[-dx, dx]` (like `getStructuringElement(MORPH_ELLIPSE)`).
#[derive(Clone, Debug)]
pub struct Strel {
    pub r: isize,
    /// for dy = -r..=r: half the row width
    pub half: Vec<isize>,
}

impl Strel {
    pub fn ellipse(size: usize) -> Strel {
        let r = (size / 2) as isize;
        let c = r;
        let half = (0..size as isize)
            .map(|i| {
                let dy = (i - r) as f64;
                if r > 0 {
                    ((c as f64) * (((r * r) as f64 - dy * dy) / (r * r) as f64).max(0.0).sqrt()).round() as isize
                } else {
                    0
                }
            })
            .collect();
        Strel { r, half }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum MorphOp {
    Erode,
    Dilate,
}

/// Erosion/dilation; pixels outside the image are skipped (like OpenCV's default border value).
pub fn morph(src: &Gray, el: &Strel, op: MorphOp) -> Gray {
    let (w, h) = (src.w, src.h);
    let ident: u8 = if op == MorphOp::Erode { 255 } else { 0 };
    let pick = |a: u8, b: u8| if op == MorphOp::Erode { a.min(b) } else { a.max(b) };
    // horizontal min/max for each distinct half-width
    let mut halves: Vec<isize> = el.half.clone();
    halves.sort_unstable();
    halves.dedup();
    let horiz: Vec<(isize, Vec<u8>)> = halves
        .iter()
        .map(|&hw| {
            let mut plane = vec![0u8; w * h];
            plane.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
                let line = &src.data[y * w..(y + 1) * w];
                for x in 0..w {
                    let lo = (x as isize - hw).max(0) as usize;
                    let hi = ((x as isize + hw) as usize).min(w - 1);
                    let mut v = ident;
                    for &p in &line[lo..=hi] {
                        v = pick(v, p);
                    }
                    row[x] = v;
                }
            });
            (hw, plane)
        })
        .collect();
    let mut out = Gray::new(w, h);
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            row[x] = ident;
        }
        for (i, &hw) in el.half.iter().enumerate() {
            let yy = y as isize + i as isize - el.r;
            if yy < 0 || yy >= h as isize {
                continue;
            }
            let plane = &horiz.iter().find(|(k, _)| *k == hw).unwrap().1;
            let line = &plane[yy as usize * w..(yy as usize + 1) * w];
            for x in 0..w {
                row[x] = pick(row[x], line[x]);
            }
        }
    });
    out
}

pub fn dilate(src: &Gray, el: &Strel) -> Gray {
    morph(src, el, MorphOp::Dilate)
}
pub fn erode(src: &Gray, el: &Strel) -> Gray {
    morph(src, el, MorphOp::Erode)
}
pub fn close(src: &Gray, el: &Strel) -> Gray {
    erode(&dilate(src, el), el)
}
pub fn open(src: &Gray, el: &Strel) -> Gray {
    dilate(&erode(src, el), el)
}

// ---------- connected regions ----------

#[derive(Clone, Copy, Debug)]
pub struct Blob {
    pub area: usize,
    pub width: usize,
    pub height: usize,
}

impl Blob {
    pub fn long_side(&self) -> usize {
        self.width.max(self.height)
    }
    /// The diagonal of the bounding rectangle — a good length measure also for slanted traces.
    pub fn length(&self) -> f64 {
        ((self.width * self.width + self.height * self.height) as f64).sqrt()
    }
    /// The mean thickness of a trace: area divided by length.
    pub fn thickness(&self) -> f64 {
        self.area as f64 / self.length().max(1.0)
    }
}

fn find(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        parent[x as usize] = parent[parent[x as usize] as usize];
        x = parent[x as usize];
    }
    x
}

/// Labels of connected regions (8-neighborhood, nonzero pixels) and their statistics. Label 0 = background.
pub fn components(mask: &Gray) -> (Vec<u32>, Vec<Blob>) {
    let (w, h) = (mask.w, mask.h);
    let mut labels = vec![0u32; w * h];
    let mut parent: Vec<u32> = vec![0];
    for y in 0..h {
        for x in 0..w {
            if mask.data[y * w + x] == 0 {
                continue;
            }
            let mut neigh = [0u32; 4];
            let mut n = 0;
            if x > 0 && labels[y * w + x - 1] != 0 {
                neigh[n] = labels[y * w + x - 1];
                n += 1;
            }
            if y > 0 {
                if x > 0 && labels[(y - 1) * w + x - 1] != 0 {
                    neigh[n] = labels[(y - 1) * w + x - 1];
                    n += 1;
                }
                if labels[(y - 1) * w + x] != 0 {
                    neigh[n] = labels[(y - 1) * w + x];
                    n += 1;
                }
                if x + 1 < w && labels[(y - 1) * w + x + 1] != 0 {
                    neigh[n] = labels[(y - 1) * w + x + 1];
                    n += 1;
                }
            }
            if n == 0 {
                let id = parent.len() as u32;
                parent.push(id);
                labels[y * w + x] = id;
            } else {
                let mut root = find(&mut parent, neigh[0]);
                for &l in &neigh[1..n] {
                    let r = find(&mut parent, l);
                    if r < root {
                        parent[root as usize] = r;
                        root = r;
                    } else if r > root {
                        parent[r as usize] = root;
                    }
                }
                labels[y * w + x] = root;
            }
        }
    }
    // flattening and numbering 1..n
    let mut remap = vec![0u32; parent.len()];
    let mut count = 0u32;
    for i in 1..parent.len() as u32 {
        let r = find(&mut parent, i);
        if remap[r as usize] == 0 {
            count += 1;
            remap[r as usize] = count;
        }
        remap[i as usize] = remap[r as usize];
    }
    let mut bbox: Vec<(usize, usize, usize, usize, usize)> = vec![(usize::MAX, usize::MAX, 0, 0, 0); count as usize + 1]; // x0,y0,x1,y1,area
    for y in 0..h {
        for x in 0..w {
            let l = labels[y * w + x];
            if l == 0 {
                continue;
            }
            let id = remap[l as usize];
            labels[y * w + x] = id;
            let b = &mut bbox[id as usize];
            b.0 = b.0.min(x);
            b.1 = b.1.min(y);
            b.2 = b.2.max(x);
            b.3 = b.3.max(y);
            b.4 += 1;
        }
    }
    let blobs =
        bbox.iter()
            .map(|b| {
                if b.4 == 0 {
                    Blob { area: 0, width: 0, height: 0 }
                } else {
                    Blob { area: b.4, width: b.2 - b.0 + 1, height: b.3 - b.1 + 1 }
                }
            })
            .collect();
    (labels, blobs)
}

/// Keeps in the mask only regions that satisfy a condition — the whole safeguard against "painting over" real detail.
pub fn filter_blobs(mask: &Gray, keep: impl Fn(&Blob) -> bool) -> Gray {
    let (labels, blobs) = components(mask);
    let lut: Vec<u8> = blobs.iter().enumerate().map(|(i, b)| if i > 0 && keep(b) { 255 } else { 0 }).collect();
    Gray { w: mask.w, h: mask.h, data: labels.iter().map(|&l| lut[l as usize]).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_eliptyczny_jak_w_opencv() {
        // 5x5: 00100 / 11111 / 11111 / 11111 / 00100
        assert_eq!(Strel::ellipse(5).half, vec![0, 2, 2, 2, 0]);
        // 3x3: a cross
        assert_eq!(Strel::ellipse(3).half, vec![0, 1, 0]);
        // 9x9
        assert_eq!(Strel::ellipse(9).half, vec![0, 3, 3, 4, 4, 4, 3, 3, 0]);
    }

    #[test]
    fn mediana_usuwa_pojedynczy_piksel() {
        let mut g = Gray { w: 9, h: 9, data: vec![100; 81] };
        g.data[40] = 255;
        assert!(median(&g, 2).data.iter().all(|&v| v == 100));
    }

    #[test]
    fn spojne_obszary_osiem_sasiedztwo_i_statystyki() {
        let mut g = Gray::new(8, 8);
        for (x, y) in [(1, 1), (2, 2), (3, 3)] {
            g.data[y * 8 + x] = 255; // a diagonal = one region under 8-neighborhood
        }
        g.data[7 * 8 + 7] = 255;
        let (_, blobs) = components(&g);
        assert_eq!(blobs.len(), 3);
        assert_eq!((blobs[1].area, blobs[1].width, blobs[1].height), (3, 3, 3));
        assert_eq!(blobs[2].area, 1);
        let kept = filter_blobs(&g, |b| b.area >= 3);
        assert_eq!(kept.count_nonzero(), 3);
    }

    #[test]
    fn dylatacja_i_erozja_sa_odwrotne_dla_duzego_obiektu() {
        let mut g = Gray::new(20, 20);
        for y in 5..15 {
            for x in 5..15 {
                g.data[y * 20 + x] = 255;
            }
        }
        let el = Strel::ellipse(5);
        assert_eq!(close(&g, &el), g);
        // opening with an elliptical element cuts the corners of a square, but adds nothing
        let opened = open(&g, &el);
        assert!(opened.count_nonzero() < g.count_nonzero());
        assert!(opened.data.iter().zip(&g.data).all(|(o, s)| *o <= *s));
        assert!(dilate(&g, &el).count_nonzero() > g.count_nonzero());
        assert!(erode(&g, &el).count_nonzero() < g.count_nonzero());
    }

    #[test]
    fn gauss_zachowuje_stala_jasnosc() {
        let g = Gray { w: 10, h: 10, data: vec![77; 100] };
        assert!(gauss_gray(&g, 5, 0.0).data.iter().all(|&v| v == 77));
    }

    #[test]
    fn dwustronny_nie_rozmywa_ostrej_krawedzi() {
        let mut img = Img::new(20, 20);
        for y in 0..20 {
            for x in 0..20 {
                let v = if x < 10 { 20 } else { 230 };
                img.data[(y * 20 + x) * 3..(y * 20 + x) * 3 + 3].copy_from_slice(&[v, v, v]);
            }
        }
        let o = bilateral(&img, 9, 60.0, 60.0);
        assert_eq!(o.px(9, 10), [20, 20, 20]);
        assert_eq!(o.px(10, 10), [230, 230, 230]);
    }
}
