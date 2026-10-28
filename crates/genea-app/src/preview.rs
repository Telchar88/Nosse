// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! A preview of formats the window (WebView) does not display itself: TIFF → JPEG. The first page; large scans are shrunk
//! to `MAX_SIDE` px on the longer side (a preview need not be full resolution, and less data goes through IPC).

use std::io::Cursor;
use std::path::Path;

use base64::Engine;
use image::{imageops::FilterType, DynamicImage, ImageFormat, ImageReader};

pub const MAX_SIDE: u32 = 2600;

/// Wczytuje TIFF (pierwsza strona) i zwraca `data:image/jpeg;base64,…`.
pub fn tiff_data_url(path: &Path) -> Result<String, String> {
    let reader = ImageReader::open(path)
        .map_err(|e| format!("Nie można odczytać pliku: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Nie można rozpoznać formatu: {e}"))?;
    let img = reader.decode().map_err(|e| format!("Tego TIFF-a nie da się pokazać w oknie ({e}). Użyj „Otwórz”."))?;
    encode(img)
}

fn encode(img: DynamicImage) -> Result<String, String> {
    let img = if img.width().max(img.height()) > MAX_SIDE { img.resize(MAX_SIDE, MAX_SIDE, FilterType::Triangle) } else { img };
    // JPEG has no alpha channel or 16 bits: we reduce to RGB8.
    let rgb = DynamicImage::ImageRgb8(img.to_rgb8());
    let mut out = Cursor::new(Vec::new());
    rgb.write_to(&mut out, ImageFormat::Jpeg).map_err(|e| format!("Nie udało się przygotować podglądu: {e}"))?;
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(out.into_inner())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiff_do_jpeg_i_zmniejszanie() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("skan.tif");
        let big = DynamicImage::ImageLuma8(image::GrayImage::from_fn(3000, 1500, |x, y| image::Luma([((x + y) % 255) as u8])));
        big.save_with_format(&path, ImageFormat::Tiff).unwrap();
        let url = tiff_data_url(&path).unwrap();
        assert!(url.starts_with("data:image/jpeg;base64,"));
        let bytes = base64::engine::general_purpose::STANDARD.decode(url.trim_start_matches("data:image/jpeg;base64,")).unwrap();
        let out = image::load_from_memory(&bytes).unwrap();
        assert_eq!((out.width(), out.height()), (MAX_SIDE, 1300)); // 3000x1500 → 2600x1300, proporcje zachowane
    }

    #[test]
    fn uszkodzony_tiff_daje_czytelny_blad() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("zly.tif");
        std::fs::write(&path, b"II*\0nie jest to tiff").unwrap();
        assert!(tiff_data_url(&path).unwrap_err().contains("Otwórz"));
    }
}
