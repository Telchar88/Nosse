// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Inpainting with Telea's method (Fast Marching) — the equivalent of OpenCV's `Inpaint(..., Telea)`.
//! Mask: nonzero pixels = to be painted over. Works on RGB, every channel with the same weights.
//!
//! A deliberate simplification relative to OpenCV: `InpaintMethod.NS` (Navier–Stokes), once used for creases, is
//! replaced by the same Telea method — both give a similar effect here, and NS is considerably more complicated.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::img::{Gray, Img};

const KNOWN: u8 = 0;
const BAND: u8 = 1;
const INSIDE: u8 = 2;
const BIG: f32 = 1.0e6;

struct Field {
    w: usize,
    h: usize,
    flag: Vec<u8>,
    t: Vec<f32>,
}

impl Field {
    #[inline]
    fn i(&self, x: isize, y: isize) -> usize {
        y as usize * self.w + x as usize
    }
    #[inline]
    fn inb(&self, x: isize, y: isize) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h
    }
    /// Solving the eikonal equation from two neighbors (like `FastMarching_solve`).
    fn solve(&self, x1: isize, y1: isize, x2: isize, y2: isize) -> f32 {
        let known = |x: isize, y: isize| self.inb(x, y) && self.flag[self.i(x, y)] == KNOWN;
        let (k1, k2) = (known(x1, y1), known(x2, y2));
        let d1 = if k1 { self.t[self.i(x1, y1)] } else { BIG };
        let d2 = if k2 { self.t[self.i(x2, y2)] } else { BIG };
        if k1 && k2 {
            let r = (2.0 - (d1 - d2) * (d1 - d2)).max(0.0).sqrt();
            let mut s = (d1 + d2 - r) / 2.0;
            if s >= d1 && s >= d2 {
                return s;
            }
            s += r;
            if s >= d1 && s >= d2 {
                return s;
            }
            return BIG;
        }
        if k1 {
            return 1.0 + d1;
        }
        if k2 {
            return 1.0 + d2;
        }
        BIG
    }
    fn dist(&self, x: isize, y: isize) -> f32 {
        self.solve(x - 1, y, x, y - 1).min(self.solve(x + 1, y, x, y - 1)).min(self.solve(x - 1, y, x, y + 1)).min(self.solve(
            x + 1,
            y,
            x,
            y + 1,
        ))
    }
}

#[inline]
fn key(t: f32) -> u32 {
    t.max(0.0).to_bits()
}

pub fn telea(src: &Img, mask: &Gray, radius: usize) -> Img {
    assert_eq!((src.w, src.h), (mask.w, mask.h));
    let (w, h) = (src.w, src.h);
    let mut out = src.clone();
    if mask.count_nonzero() == 0 {
        return out;
    }
    let range = radius.max(1) as isize;
    let mut f = Field { w, h, flag: vec![KNOWN; w * h], t: vec![0.0; w * h] };
    for i in 0..w * h {
        if mask.data[i] != 0 {
            f.flag[i] = INSIDE;
            f.t[i] = BIG;
        }
    }

    // 1. The distance from the hole for known pixels nearby (needed for the "level" weights): a march outwards,
    // up to `range + 1` from the edge. Farther known pixels keep T = 0.
    {
        let mut g = Field { w, h, flag: vec![INSIDE; w * h], t: vec![BIG; w * h] };
        let mut heap: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::new();
        for y in 0..h as isize {
            for x in 0..w as isize {
                let i = f.i(x, y);
                if f.flag[i] != INSIDE {
                    continue;
                }
                // hole pixels are "known" in this march (T = 0), and it grows into the known area
                g.flag[i] = KNOWN;
                g.t[i] = 0.0;
            }
        }
        for y in 0..h as isize {
            for x in 0..w as isize {
                let i = f.i(x, y);
                if g.flag[i] == KNOWN {
                    continue;
                }
                let touches =
                    [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|(dx, dy)| g.inb(x + dx, y + dy) && g.flag[g.i(x + dx, y + dy)] == KNOWN);
                if touches {
                    g.flag[i] = BAND;
                    g.t[i] = 1.0;
                    heap.push(Reverse((key(1.0), i)));
                }
            }
        }
        let limit = (range + 1) as f32;
        while let Some(Reverse((_, i))) = heap.pop() {
            if g.flag[i] == KNOWN {
                continue;
            }
            g.flag[i] = KNOWN;
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x + dx, y + dy);
                if !g.inb(nx, ny) {
                    continue;
                }
                let ni = g.i(nx, ny);
                if g.flag[ni] == KNOWN {
                    continue;
                }
                let d = g.dist(nx, ny);
                if d < g.t[ni] && d <= limit {
                    g.t[ni] = d;
                    g.flag[ni] = BAND;
                    heap.push(Reverse((key(d), ni)));
                }
            }
        }
        for i in 0..w * h {
            if f.flag[i] == KNOWN {
                f.t[i] = if g.t[i] >= BIG { 0.0 } else { (g.t[i] - 1.0).max(0.0) };
            }
        }
    }

    // 2. The march into the hole. The starting band = known pixels next to the hole (T = 0); each hole pixel is
    // filled when it enters the band (as in OpenCV), from known or already filled neighbors.
    let mut heap: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::new();
    for y in 0..h as isize {
        for x in 0..w as isize {
            let i = f.i(x, y);
            if f.flag[i] != KNOWN {
                continue;
            }
            let touches =
                [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|(dx, dy)| f.inb(x + dx, y + dy) && f.flag[f.i(x + dx, y + dy)] == INSIDE);
            if touches {
                f.flag[i] = BAND;
                f.t[i] = 0.0;
                heap.push(Reverse((key(0.0), i)));
            }
        }
    }
    while let Some(Reverse((_, i))) = heap.pop() {
        f.flag[i] = KNOWN;
        let (x, y) = ((i % w) as isize, (i / w) as isize);
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let (nx, ny) = (x + dx, y + dy);
            if !f.inb(nx, ny) {
                continue;
            }
            let ni = f.i(nx, ny);
            if f.flag[ni] != INSIDE {
                continue;
            }
            let d = f.dist(nx, ny);
            f.t[ni] = if d >= BIG { f.t[i] + 1.0 } else { d };
            paint_pixel(&f, &mut out, nx, ny, range);
            f.flag[ni] = BAND;
            heap.push(Reverse((key(f.t[ni]), ni)));
        }
    }
    out
}
fn paint_pixel(f: &Field, out: &mut Img, x: isize, y: isize, range: isize) {
    let (w, _h) = (f.w, f.h);
    // gradient T w (x, y)
    let tt = |xx: isize, yy: isize| f.t[f.i(xx, yy)];
    let ok = |xx: isize, yy: isize| f.inb(xx, yy) && f.flag[f.i(xx, yy)] != INSIDE;
    let grad = |xp: bool, xm: bool, vp: f32, vm: f32, v0: f32| -> f32 {
        if xp {
            if xm {
                (vp - vm) * 0.5
            } else {
                vp - v0
            }
        } else if xm {
            v0 - vm
        } else {
            0.0
        }
    };
    let t0 = tt(x, y);
    let gx =
        grad(ok(x + 1, y), ok(x - 1, y), if ok(x + 1, y) { tt(x + 1, y) } else { 0.0 }, if ok(x - 1, y) { tt(x - 1, y) } else { 0.0 }, t0);
    let gy =
        grad(ok(x, y + 1), ok(x, y - 1), if ok(x, y + 1) { tt(x, y + 1) } else { 0.0 }, if ok(x, y - 1) { tt(x, y - 1) } else { 0.0 }, t0);
    let mut ia = [0f64; 3];
    let mut jx = [0f64; 3];
    let mut jy = [0f64; 3];
    let mut s = [0f64; 3];
    for ny in (y - range)..=(y + range) {
        for nx in (x - range)..=(x + range) {
            if !f.inb(nx, ny) || f.flag[f.i(nx, ny)] == INSIDE || (nx == x && ny == y) {
                continue;
            }
            let (dxv, dyv) = ((x - nx) as f32, (y - ny) as f32);
            let dist2 = dxv * dxv + dyv * dyv;
            if dist2 > (range * range) as f32 {
                continue;
            }
            let dst = 1.0 / (dist2.sqrt() * dist2);
            let lev = 1.0 / (1.0 + (tt(nx, ny) - t0).abs());
            let mut dir = (dxv * gx + dyv * gy).abs();
            if dir <= 0.01 {
                dir = 0.000001;
            }
            let wgt = (dst * lev * dir).abs() as f64;
            // gradient obrazu w znanym pikselu
            let known = |xx: isize, yy: isize| f.inb(xx, yy) && f.flag[f.i(xx, yy)] != INSIDE;
            for c in 0..3 {
                let val = |xx: isize, yy: isize| out.data[(yy as usize * w + xx as usize) * 3 + c] as f64;
                let gix = if known(nx + 1, ny) {
                    if known(nx - 1, ny) {
                        (val(nx + 1, ny) - val(nx - 1, ny)) * 0.5
                    } else {
                        val(nx + 1, ny) - val(nx, ny)
                    }
                } else if known(nx - 1, ny) {
                    val(nx, ny) - val(nx - 1, ny)
                } else {
                    0.0
                };
                let giy = if known(nx, ny + 1) {
                    if known(nx, ny - 1) {
                        (val(nx, ny + 1) - val(nx, ny - 1)) * 0.5
                    } else {
                        val(nx, ny + 1) - val(nx, ny)
                    }
                } else if known(nx, ny - 1) {
                    val(nx, ny) - val(nx, ny - 1)
                } else {
                    0.0
                };
                ia[c] += wgt * val(nx, ny);
                jx[c] -= wgt * gix * dxv as f64;
                jy[c] -= wgt * giy * dyv as f64;
                s[c] += wgt;
            }
        }
    }
    let di = (y as usize * w + x as usize) * 3;
    for c in 0..3 {
        if s[c] > 0.0 {
            let v = ia[c] / s[c] + (jx[c] + jy[c]) / ((jx[c] * jx[c] + jy[c] * jy[c]).sqrt() + 1.0e-20) + 0.5;
            out.data[di + c] = v.floor().clamp(0.0, 255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Img {
        let mut img = Img::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let v = (x * 4 + y) as u8;
                img.data[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[v, v / 2, 200]);
            }
        }
        img
    }

    #[test]
    fn plama_na_gladkim_tle_znika() {
        let clean = gradient(40, 40);
        let mut dirty = clean.clone();
        let mut mask = Gray::new(40, 40);
        for y in 18..22 {
            for x in 18..22 {
                dirty.data[(y * 40 + x) * 3..(y * 40 + x) * 3 + 3].copy_from_slice(&[0, 0, 0]);
                mask.data[y * 40 + x] = 255;
            }
        }
        let fixed = telea(&dirty, &mask, 3);
        let mut worst = 0i32;
        for y in 18..22 {
            for x in 18..22 {
                for c in 0..3 {
                    worst = worst.max((fixed.data[(y * 40 + x) * 3 + c] as i32 - clean.data[(y * 40 + x) * 3 + c] as i32).abs());
                }
            }
        }
        assert!(worst <= 12, "największy błąd w otworze: {worst}");
        // nothing changes outside the mask
        assert_eq!(fixed.px(5, 5), dirty.px(5, 5));
    }

    #[test]
    fn pusta_maska_nic_nie_zmienia() {
        let img = gradient(10, 10);
        assert_eq!(telea(&img, &Gray::new(10, 10), 3), img);
    }

    #[test]
    fn cienka_rysa_przez_caly_obraz_jest_zamalowana() {
        let clean = gradient(60, 60);
        let mut dirty = clean.clone();
        let mut mask = Gray::new(60, 60);
        for y in 0..60 {
            for x in 29..31 {
                dirty.data[(y * 60 + x) * 3..(y * 60 + x) * 3 + 3].copy_from_slice(&[255, 255, 255]);
                mask.data[y * 60 + x] = 255;
            }
        }
        let fixed = telea(&dirty, &mask, 5);
        let err: i32 = (0..60).map(|y| (fixed.data[(y * 60 + 30) * 3] as i32 - clean.data[(y * 60 + 30) * 3] as i32).abs()).max().unwrap();
        assert!(err <= 10, "błąd w rysie: {err}");
    }
}
