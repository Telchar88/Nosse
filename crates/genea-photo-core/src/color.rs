// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Konwersje barw w konwencji 8-bitowej OpenCV: szarość, Lab (L 0..255, a/b z przesunięciem 128), HSV (H 0..179).

use rayon::prelude::*;

use crate::img::{sat, sat64, Gray, Img};

/// BGR2GRAY w arytmetyce stałoprzecinkowej OpenCV (tu dla kolejności R,G,B).
#[inline]
pub fn gray_of(r: u8, g: u8, b: u8) -> u8 {
    ((r as u32 * 4899 + g as u32 * 9617 + b as u32 * 1868 + 8192) >> 14) as u8
}

pub fn to_gray(img: &Img) -> Gray {
    let mut out = Gray::new(img.w, img.h);
    out.data.par_iter_mut().enumerate().for_each(|(i, o)| *o = gray_of(img.data[i * 3], img.data[i * 3 + 1], img.data[i * 3 + 2]));
    out
}

pub fn gray_to_rgb(g: &Gray) -> Img {
    Img { w: g.w, h: g.h, data: g.data.iter().flat_map(|&v| [v, v, v]).collect() }
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}
fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn lab_f(t: f32) -> f32 {
    if t > 0.008856 {
        t.cbrt()
    } else {
        7.787 * t + 16.0 / 116.0
    }
}
fn lab_finv(t: f32) -> f32 {
    if t > 0.206893 {
        t * t * t
    } else {
        (t - 16.0 / 116.0) / 7.787
    }
}

const XN: f32 = 0.950456;
const ZN: f32 = 1.088754;

/// RGB → Lab 8-bit; zwraca trzy płaszczyzny (L, a, b).
pub fn to_lab(img: &Img) -> [Gray; 3] {
    let lut: Vec<f32> = (0..256).map(|i| srgb_to_linear(i as f32 / 255.0)).collect();
    let n = img.w * img.h;
    let mut l = vec![0u8; n];
    let mut a = vec![0u8; n];
    let mut b = vec![0u8; n];
    l.par_iter_mut().zip(a.par_iter_mut()).zip(b.par_iter_mut()).enumerate().for_each(|(i, ((lo, ao), bo))| {
        let (r, g, bl) = (lut[img.data[i * 3] as usize], lut[img.data[i * 3 + 1] as usize], lut[img.data[i * 3 + 2] as usize]);
        let x = (0.412453 * r + 0.357580 * g + 0.180423 * bl) / XN;
        let y = 0.212671 * r + 0.715160 * g + 0.072169 * bl;
        let z = (0.019334 * r + 0.119193 * g + 0.950227 * bl) / ZN;
        let (fx, fy, fz) = (lab_f(x), lab_f(y), lab_f(z));
        let ll = if y > 0.008856 { 116.0 * fy - 16.0 } else { 903.3 * y };
        *lo = sat(ll * 255.0 / 100.0);
        *ao = sat(500.0 * (fx - fy) + 128.0);
        *bo = sat(200.0 * (fy - fz) + 128.0);
    });
    [Gray { w: img.w, h: img.h, data: l }, Gray { w: img.w, h: img.h, data: a }, Gray { w: img.w, h: img.h, data: b }]
}

pub fn from_lab(l: &Gray, a: &Gray, b: &Gray) -> Img {
    let n = l.w * l.h;
    let mut data = vec![0u8; n * 3];
    data.par_chunks_mut(3).enumerate().for_each(|(i, px)| {
        let ll = l.data[i] as f32 * 100.0 / 255.0;
        let aa = a.data[i] as f32 - 128.0;
        let bb = b.data[i] as f32 - 128.0;
        let fy = (ll + 16.0) / 116.0;
        let y = if ll > 7.9996 { fy * fy * fy } else { ll / 903.3 };
        let fx = fy + aa / 500.0;
        let fz = fy - bb / 200.0;
        let x = lab_finv(fx) * XN;
        let z = lab_finv(fz) * ZN;
        let y = if ll > 7.9996 { y } else { lab_finv(fy) };
        let r = 3.240479 * x - 1.537_15 * y - 0.498535 * z;
        let g = -0.969256 * x + 1.875991 * y + 0.041556 * z;
        let bl = 0.055648 * x - 0.204043 * y + 1.057311 * z;
        px[0] = sat(linear_to_srgb(r.clamp(0.0, 1.0)) * 255.0);
        px[1] = sat(linear_to_srgb(g.clamp(0.0, 1.0)) * 255.0);
        px[2] = sat(linear_to_srgb(bl.clamp(0.0, 1.0)) * 255.0);
    });
    Img { w: l.w, h: l.h, data }
}

/// RGB → HSV 8-bit (H 0..179).
pub fn to_hsv(img: &Img) -> [Gray; 3] {
    let n = img.w * img.h;
    let mut h = vec![0u8; n];
    let mut s = vec![0u8; n];
    let mut v = vec![0u8; n];
    for i in 0..n {
        let (r, g, b) = (img.data[i * 3] as f32, img.data[i * 3 + 1] as f32, img.data[i * 3 + 2] as f32);
        let mx = r.max(g).max(b);
        let mn = r.min(g).min(b);
        let d = mx - mn;
        v[i] = mx as u8;
        s[i] = if mx > 0.0 { sat(255.0 * d / mx) } else { 0 };
        let hue = if d <= 0.0 {
            0.0
        } else if mx == r {
            60.0 * (g - b) / d
        } else if mx == g {
            120.0 + 60.0 * (b - r) / d
        } else {
            240.0 + 60.0 * (r - g) / d
        };
        let hue = if hue < 0.0 { hue + 360.0 } else { hue };
        h[i] = sat(hue / 2.0).min(179);
    }
    [Gray { w: img.w, h: img.h, data: h }, Gray { w: img.w, h: img.h, data: s }, Gray { w: img.w, h: img.h, data: v }]
}

pub fn from_hsv(h: &Gray, s: &Gray, v: &Gray) -> Img {
    let n = h.w * h.h;
    let mut data = vec![0u8; n * 3];
    for i in 0..n {
        let hh = h.data[i] as f64 * 2.0;
        let ss = s.data[i] as f64 / 255.0;
        let vv = v.data[i] as f64;
        let c = vv * ss;
        let hp = hh / 60.0;
        let x = c * (1.0 - ((hp % 2.0) - 1.0).abs());
        let (r1, g1, b1) = match hp as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = vv - c;
        data[i * 3] = sat64(r1 + m);
        data[i * 3 + 1] = sat64(g1 + m);
        data[i * 3 + 2] = sat64(b1 + m);
    }
    Img { w: h.w, h: h.h, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_i_hsv_wracaja_prawie_do_oryginalu() {
        let mut img = Img::new(16, 16);
        for i in 0..256 {
            img.data[i * 3] = (i * 7 % 256) as u8;
            img.data[i * 3 + 1] = (i * 13 % 256) as u8;
            img.data[i * 3 + 2] = (i * 29 % 256) as u8;
        }
        let [l, a, b] = to_lab(&img);
        let back = from_lab(&l, &a, &b);
        let diffs: Vec<i32> = img.data.iter().zip(&back.data).map(|(x, y)| (*x as i32 - *y as i32).abs()).collect();
        let mean = diffs.iter().sum::<i32>() as f64 / diffs.len() as f64;
        assert!(mean < 1.5 && *diffs.iter().max().unwrap() <= 14, "Lab: średnia {mean}, największa {}", diffs.iter().max().unwrap());
        let [h, s, v] = to_hsv(&img);
        let back = from_hsv(&h, &s, &v);
        let worst = img.data.iter().zip(&back.data).map(|(x, y)| (*x as i32 - *y as i32).abs()).max().unwrap();
        assert!(worst <= 6, "HSV: największa różnica {worst}"); // H ma tylko 180 stopni
    }

    #[test]
    fn szarosc_jak_w_opencv() {
        assert_eq!(gray_of(255, 255, 255), 255);
        assert_eq!(gray_of(0, 0, 0), 0);
        assert_eq!(gray_of(255, 0, 0), 76); // 0.299*255 = 76.2
    }
}
