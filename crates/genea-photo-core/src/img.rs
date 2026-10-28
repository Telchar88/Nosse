// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Podstawowe typy obrazu: RGB 8-bit (przeplot) i jeden kanał 8-bit. Zero zależności poza standardową biblioteką.

use rayon::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    /// R,G,B,R,G,B,… (długość = w·h·3)
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Img {
    pub fn new(w: usize, h: usize) -> Img {
        Img { w, h, data: vec![0; w * h * 3] }
    }
    pub fn filled(w: usize, h: usize, rgb: [u8; 3]) -> Img {
        let mut data = Vec::with_capacity(w * h * 3);
        for _ in 0..w * h {
            data.extend_from_slice(&rgb);
        }
        Img { w, h, data }
    }
    #[inline]
    pub fn px(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.w + x) * 3;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }
    /// Rozdziela na trzy płaszczyzny.
    pub fn split(&self) -> [Gray; 3] {
        let n = self.w * self.h;
        let mut p = [vec![0u8; n], vec![0u8; n], vec![0u8; n]];
        for i in 0..n {
            p[0][i] = self.data[i * 3];
            p[1][i] = self.data[i * 3 + 1];
            p[2][i] = self.data[i * 3 + 2];
        }
        let [a, b, c] = p;
        [Gray { w: self.w, h: self.h, data: a }, Gray { w: self.w, h: self.h, data: b }, Gray { w: self.w, h: self.h, data: c }]
    }
    pub fn merge(r: &Gray, g: &Gray, b: &Gray) -> Img {
        let n = r.w * r.h;
        let mut data = vec![0u8; n * 3];
        for i in 0..n {
            data[i * 3] = r.data[i];
            data[i * 3 + 1] = g.data[i];
            data[i * 3 + 2] = b.data[i];
        }
        Img { w: r.w, h: r.h, data }
    }
    /// Obrót o wielokrotność 90° (0, 90, 180, 270 zgodnie z ruchem wskazówek zegara).
    pub fn rotated(&self, deg: i32) -> Img {
        match deg.rem_euclid(360) {
            90 => {
                let mut o = Img::new(self.h, self.w);
                for y in 0..self.h {
                    for x in 0..self.w {
                        let (nx, ny) = (self.h - 1 - y, x);
                        let s = (y * self.w + x) * 3;
                        let d = (ny * o.w + nx) * 3;
                        o.data[d..d + 3].copy_from_slice(&self.data[s..s + 3]);
                    }
                }
                o
            }
            180 => {
                let mut o = Img::new(self.w, self.h);
                let n = self.w * self.h;
                for i in 0..n {
                    let j = n - 1 - i;
                    o.data[j * 3..j * 3 + 3].copy_from_slice(&self.data[i * 3..i * 3 + 3]);
                }
                o
            }
            270 => {
                let mut o = Img::new(self.h, self.w);
                for y in 0..self.h {
                    for x in 0..self.w {
                        let (nx, ny) = (y, self.w - 1 - x);
                        let s = (y * self.w + x) * 3;
                        let d = (ny * o.w + nx) * 3;
                        o.data[d..d + 3].copy_from_slice(&self.data[s..s + 3]);
                    }
                }
                o
            }
            _ => self.clone(),
        }
    }
    /// Wycinek (współrzędne przycięte do obrazu).
    pub fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Img {
        let x = x.min(self.w);
        let y = y.min(self.h);
        let w = w.min(self.w - x);
        let h = h.min(self.h - y);
        let mut o = Img::new(w, h);
        for row in 0..h {
            let s = ((y + row) * self.w + x) * 3;
            o.data[row * w * 3..(row + 1) * w * 3].copy_from_slice(&self.data[s..s + w * 3]);
        }
        o
    }
    /// Zmniejsza tak, by dłuższy bok miał co najwyżej `max_side` (filtr powierzchniowy/trójkątny); nie powiększa.
    pub fn downscaled(&self, max_side: usize) -> Img {
        let long = self.w.max(self.h);
        if long <= max_side {
            return self.clone();
        }
        let k = max_side as f64 / long as f64;
        self.resized(((self.w as f64 * k).round() as usize).max(1), ((self.h as f64 * k).round() as usize).max(1))
    }
    /// Zmiana rozmiaru: uśrednianie obszarów (zmniejszanie) albo interpolacja dwuliniowa (powiększanie).
    pub fn resized(&self, nw: usize, nh: usize) -> Img {
        if nw == self.w && nh == self.h {
            return self.clone();
        }
        let mut o = Img::new(nw, nh);
        let (sw, sh) = (self.w as f64, self.h as f64);
        let (xs, ys) = (sw / nw as f64, sh / nh as f64);
        o.data.par_chunks_mut(nw * 3).enumerate().for_each(|(y, row)| {
            for x in 0..nw {
                if xs > 1.0 || ys > 1.0 {
                    // średnia z prostokąta źródłowego
                    let x0 = (x as f64 * xs).floor() as usize;
                    let x1 = (((x + 1) as f64 * xs).ceil() as usize).min(self.w).max(x0 + 1);
                    let y0 = (y as f64 * ys).floor() as usize;
                    let y1 = (((y + 1) as f64 * ys).ceil() as usize).min(self.h).max(y0 + 1);
                    let mut acc = [0u64; 3];
                    for yy in y0..y1 {
                        for xx in x0..x1 {
                            let i = (yy * self.w + xx) * 3;
                            acc[0] += self.data[i] as u64;
                            acc[1] += self.data[i + 1] as u64;
                            acc[2] += self.data[i + 2] as u64;
                        }
                    }
                    let n = ((x1 - x0) * (y1 - y0)) as u64;
                    for c in 0..3 {
                        row[x * 3 + c] = ((acc[c] + n / 2) / n) as u8;
                    }
                } else {
                    let fx = ((x as f64 + 0.5) * xs - 0.5).max(0.0);
                    let fy = ((y as f64 + 0.5) * ys - 0.5).max(0.0);
                    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
                    let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
                    let (ax, ay) = (fx - x0 as f64, fy - y0 as f64);
                    for c in 0..3 {
                        let g = |xx: usize, yy: usize| self.data[(yy * self.w + xx) * 3 + c] as f64;
                        let v = g(x0, y0) * (1.0 - ax) * (1.0 - ay)
                            + g(x1, y0) * ax * (1.0 - ay)
                            + g(x0, y1) * (1.0 - ax) * ay
                            + g(x1, y1) * ax * ay;
                        row[x * 3 + c] = v.round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        });
        o
    }
}

impl Gray {
    pub fn new(w: usize, h: usize) -> Gray {
        Gray { w, h, data: vec![0; w * h] }
    }
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> u8 {
        self.data[y * self.w + x]
    }
    pub fn count_nonzero(&self) -> usize {
        self.data.iter().filter(|&&v| v != 0).count()
    }
    pub fn rotated(&self, deg: i32) -> Gray {
        let rgb = Img { w: self.w, h: self.h, data: self.data.iter().flat_map(|&v| [v, v, v]).collect() };
        let r = rgb.rotated(deg);
        Gray { w: r.w, h: r.h, data: r.data.chunks(3).map(|p| p[0]).collect() }
    }
    pub fn resized(&self, nw: usize, nh: usize) -> Gray {
        let rgb = Img { w: self.w, h: self.h, data: self.data.iter().flat_map(|&v| [v, v, v]).collect() };
        let r = rgb.resized(nw, nh);
        Gray { w: nw, h: nh, data: r.data.chunks(3).map(|p| p[0]).collect() }
    }
}

/// Zaokrąglenie z nasyceniem do u8 (jak `saturate_cast<uchar>`).
#[inline]
pub fn sat(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}
#[inline]
pub fn sat64(v: f64) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// Odbicie indeksu (BORDER_REFLECT_101): -1 → 1, n → n-2.
#[inline]
pub fn reflect101(i: isize, n: usize) -> usize {
    if n == 1 {
        return 0;
    }
    let n = n as isize;
    let mut i = i;
    loop {
        if i < 0 {
            i = -i;
        } else if i >= n {
            i = 2 * (n - 1) - i;
        } else {
            return i as usize;
        }
    }
}
