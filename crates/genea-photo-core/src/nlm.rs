//! Odszumianie non-local means (odpowiednik `fastNlMeansDenoisingColored`): obraz → Lab, osobno jasność (h) i barwa (h),
//! okno szablonu 7×7, okno wyszukiwania 15×15. Waga = exp(-d²/h²), gdzie d² to średnia kwadratów różnic w szablonie
//! (dla barwy: średnia z obu kanałów). Dla przesunięcia (dx, dy) różnice liczone są raz na całym obrazie i sumowane
//! filtrem pudełkowym, więc koszt to ~okno wyszukiwania × liczba pikseli, rozłożony na wszystkie rdzenie.

use rayon::prelude::*;

use crate::color::{from_lab, to_lab};
use crate::img::{reflect101, sat, Gray, Img};

pub fn denoise_colored(src: &Img, h: f32, template: usize, search: usize) -> Img {
    let [l, a, b] = to_lab(src);
    let l2 = nlm_planes(&[&l], h, template, search).remove(0);
    let mut ab = nlm_planes(&[&a, &b], h, template, search);
    let b2 = ab.remove(1);
    let a2 = ab.remove(0);
    from_lab(&l2, &a2, &b2)
}

/// NLM dla 1 lub 2 płaszczyzn liczonych wspólnym dystansem.
pub fn nlm_planes(planes: &[&Gray], h: f32, template: usize, search: usize) -> Vec<Gray> {
    let (w, hh) = (planes[0].w, planes[0].h);
    let cn = planes.len();
    let tr = template / 2;
    let sr = search / 2;
    let pad = tr + sr;
    let (pw, ph) = (w + 2 * pad, hh + 2 * pad);
    // plansze z obramowaniem (reflect101)
    let padded: Vec<Vec<u8>> = planes
        .iter()
        .map(|p| {
            let mut o = vec![0u8; pw * ph];
            for y in 0..ph {
                let sy = reflect101(y as isize - pad as isize, hh);
                for x in 0..pw {
                    o[y * pw + x] = p.data[sy * w + reflect101(x as isize - pad as isize, w)];
                }
            }
            o
        })
        .collect();

    // waga z tablicy: x = dist·inv = (średni kwadrat różnic)/(h²·cn); exp(-x) próbkowane po 1/BINS_PER_UNIT
    const RANGE: f32 = 10.0; // dla x ≥ RANGE waga < 5e-5 — pomijamy
    const BINS: usize = 1024;
    let scale = BINS as f32 / RANGE;
    let lut: Vec<f32> = (0..BINS).map(|i| (-((i as f32 + 0.5) / scale)).exp()).collect();
    let mul = scale / (h * h * cn as f32 * (template * template) as f32);

    let (dw, dh) = (w + 2 * tr, hh + 2 * tr); // obszar różnic: obraz z marginesem szablonu
    let mut sum_w = vec![0f32; w * hh];
    let mut sum_v = vec![0f32; w * hh * cn];
    let block = 16usize;
    let mut hs = vec![0u32; dh * w];
    for oy in -(sr as isize)..=(sr as isize) {
        for ox in -(sr as isize)..=(sr as isize) {
            // A: różnice kwadratowe i suma pozioma okna `template` dla każdego wiersza obszaru
            hs.par_chunks_mut(w).enumerate().for_each_init(
                || vec![0u32; dw],
                |d, (y, row)| {
                    let py = y + sr;
                    let qy = (py as isize + oy) as usize;
                    let qx0 = (sr as isize + ox) as usize;
                    for c in 0..cn {
                        let a = &padded[c][py * pw + sr..py * pw + sr + dw];
                        let b = &padded[c][qy * pw + qx0..qy * pw + qx0 + dw];
                        if c == 0 {
                            for x in 0..dw {
                                let df = a[x] as i32 - b[x] as i32;
                                d[x] = (df * df) as u32;
                            }
                        } else {
                            for x in 0..dw {
                                let df = a[x] as i32 - b[x] as i32;
                                d[x] += (df * df) as u32;
                            }
                        }
                    }
                    let mut s: u32 = d[..template].iter().sum();
                    row[0] = s;
                    for x in 1..w {
                        s = s + d[x + template - 1] - d[x - 1];
                        row[x] = s;
                    }
                },
            );
            // B: suma pionowa (przesuwane okno w obrębie bloku wierszy), waga z tablicy, akumulacja
            let hs_ref = &hs;
            let padded_ref = &padded;
            sum_w
                .par_chunks_mut(block * w)
                .zip(sum_v.par_chunks_mut(block * w * cn))
                .enumerate()
                .for_each(|(bi, (wchunk, vchunk))| {
                    let y0 = bi * block;
                    let rows = wchunk.len() / w;
                    let mut vs = vec![0u32; w];
                    for t in 0..template {
                        let line = &hs_ref[(y0 + t) * w..(y0 + t + 1) * w];
                        for x in 0..w {
                            vs[x] += line[x];
                        }
                    }
                    for r in 0..rows {
                        let y = y0 + r;
                        if r > 0 {
                            let add = &hs_ref[(y + template - 1) * w..(y + template) * w];
                            let sub = &hs_ref[(y - 1) * w..y * w];
                            for x in 0..w {
                                vs[x] = vs[x] + add[x] - sub[x];
                            }
                        }
                        let qy = ((y + pad) as isize + oy) as usize;
                        let qrow = qy * pw + (pad as isize + ox) as usize;
                        for x in 0..w {
                            let idx = (vs[x] as f32 * mul) as usize;
                            if idx >= BINS {
                                continue;
                            }
                            let weight = lut[idx];
                            wchunk[r * w + x] += weight;
                            for c in 0..cn {
                                vchunk[(r * w + x) * cn + c] += weight * padded_ref[c][qrow + x] as f32;
                            }
                        }
                    }
                });
        }
    }
    (0..cn)
        .map(|c| Gray { w, h: hh, data: (0..w * hh).map(|i| sat(sum_v[i * cn + c] / sum_w[i])).collect() })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;

    fn noisy(seed: u32) -> (Img, Img) {
        let (w, h) = (64, 64);
        let mut clean = Img::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let v = if x < 32 { 70 } else { 180 };
                clean.data[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[v, v, v]);
            }
        }
        let mut s = seed;
        let mut rnd = || {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            ((s >> 16) as i32 % 21) - 10
        };
        let mut n = clean.clone();
        for v in n.data.iter_mut() {
            *v = (*v as i32 + rnd()).clamp(0, 255) as u8;
        }
        (clean, n)
    }

    fn mse(a: &Img, b: &Img) -> f64 {
        a.data.iter().zip(&b.data).map(|(x, y)| ((*x as f64) - (*y as f64)).powi(2)).sum::<f64>() / a.data.len() as f64
    }

    #[test]
    fn szum_maleje_a_krawedz_zostaje() {
        let (clean, noisy) = noisy(7);
        let den = denoise_colored(&noisy, 8.0, 7, 15);
        assert!(mse(&den, &clean) < mse(&noisy, &clean) * 0.5, "mse {} -> {}", mse(&noisy, &clean), mse(&den, &clean));
        // krawędź nadal ostra: piksele tuż po obu stronach różnią się o ponad 90
        let l = den.px(30, 32)[0] as i32;
        let r = den.px(34, 32)[0] as i32;
        assert!(r - l > 90, "krawędź rozmyta: {l} / {r}");
    }

    #[test]
    fn jednolity_obraz_zostaje_jednolity() {
        let img = Img::filled(30, 30, [120, 90, 60]);
        let den = denoise_colored(&img, 6.0, 7, 15);
        let worst = img.data.iter().zip(&den.data).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        assert!(worst <= 2, "{worst}");
    }
}
