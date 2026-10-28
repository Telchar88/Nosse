// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Loading and saving image files. Everything goes through bytes (`std::fs`), so Polish characters in paths
//! are no trouble. Loading applies the EXIF orientation (like OpenCV); 16-bit TIFFs are reduced to 8 bits.
//! Saving goes through a temporary file alongside and a rename — an interrupted write does not leave a corrupted file.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageDecoder, ImageReader};

use crate::exif::Exif;
use crate::img::Img;

#[derive(Debug, thiserror::Error)]
pub enum ImageIoError {
    #[error("Nie można odczytać pliku: {0}")]
    Io(#[from] std::io::Error),
    #[error("Nie można zdekodować obrazu: {0}")]
    Decode(String),
    #[error("Nie można zapisać obrazu: {0}")]
    Encode(String),
}

pub const SUPPORTED: [&str; 8] = ["jpg", "jpeg", "png", "tif", "tiff", "bmp", "gif", "webp"];

pub fn is_image_path(p: &Path) -> bool {
    p.extension().map(|e| SUPPORTED.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false)
}

pub fn decode(bytes: &[u8]) -> Result<Img, ImageIoError> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| ImageIoError::Decode(e.to_string()))?;
    let mut decoder = reader.into_decoder().map_err(|e| ImageIoError::Decode(e.to_string()))?;
    let orientation = decoder.orientation().ok();
    let mut dynimg = DynamicImage::from_decoder(decoder).map_err(|e| ImageIoError::Decode(e.to_string()))?;
    if let Some(o) = orientation {
        dynimg.apply_orientation(o);
    }
    let rgb = dynimg.to_rgb8();
    Ok(Img { w: rgb.width() as usize, h: rgb.height() as usize, data: rgb.into_raw() })
}

pub fn load(path: &Path) -> Result<Img, ImageIoError> {
    decode(&std::fs::read(path)?)
}

/// Dimensions without decoding the whole image (the header).
pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_dimensions().ok()
}

fn temp_for(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|s| s.to_os_string()).unwrap_or_default();
    name.push(".retusz_tmp");
    path.with_file_name(name)
}

/// Encodes to memory according to the target file's extension (no metadata).
pub fn encode(img: &Img, ext: &str, jpeg_quality: u8, tiff_lzw: bool) -> Result<Vec<u8>, ImageIoError> {
    encode_with_exif(img, ext, jpeg_quality, tiff_lzw, None)
}

/// Encodes and — for JPEG and TIFF — attaches EXIF metadata (already cleaned by `Exif::sanitized`).
pub fn encode_with_exif(img: &Img, ext: &str, jpeg_quality: u8, tiff_lzw: bool, exif: Option<&Exif>) -> Result<Vec<u8>, ImageIoError> {
    let enc = |e: &dyn std::fmt::Display| ImageIoError::Encode(e.to_string());
    let mut out = Vec::new();
    match ext.to_lowercase().as_str() {
        "jpg" | "jpeg" => {
            let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, jpeg_quality.clamp(1, 100));
            e.encode(&img.data, img.w as u32, img.h as u32, image::ExtendedColorType::Rgb8).map_err(|x| enc(&x))?;
            if let Some(x) = exif.filter(|x| !x.is_empty()) {
                out = x.write_into_jpeg(&out);
            }
        }
        "png" => {
            let e = image::codecs::png::PngEncoder::new(&mut out);
            image::ImageEncoder::write_image(e, &img.data, img.w as u32, img.h as u32, image::ExtendedColorType::Rgb8)
                .map_err(|x| enc(&x))?;
        }
        "tif" | "tiff" => {
            let mut cur = Cursor::new(Vec::new());
            {
                let mut e = tiff::encoder::TiffEncoder::new(&mut cur).map_err(|x| enc(&x))?;
                if tiff_lzw {
                    e = e.with_compression(tiff::encoder::Compression::Lzw);
                }
                let exif = exif.filter(|x| !x.is_empty());
                // the Exif and GPS sub-directories must be created BEFORE the image directory (we point to them from IFD0)
                let sub = |e: &mut tiff::encoder::TiffEncoder<&mut Cursor<Vec<u8>>>,
                           entries: &[crate::exif::Entry]|
                 -> Result<Option<u32>, ImageIoError> {
                    if entries.is_empty() {
                        return Ok(None);
                    }
                    let mut d = e.extra_directory().map_err(|x| enc(&x))?;
                    for en in entries {
                        crate::exif::write_entry(&mut d, en).map_err(|x| enc(&x))?;
                    }
                    Ok(Some(d.finish_with_offsets().map_err(|x| enc(&x))?.offset))
                };
                let (exif_off, gps_off) = match exif {
                    Some(x) => (sub(&mut e, &x.exif)?, sub(&mut e, &x.gps)?),
                    None => (None, None),
                };
                let mut image = e.new_image::<tiff::encoder::colortype::RGB8>(img.w as u32, img.h as u32).map_err(|x| enc(&x))?;
                if let Some(x) = exif {
                    x.write_ifd0_tags(image.encoder()).map_err(|x| enc(&x))?;
                    if let Some(o) = exif_off {
                        image.encoder().write_tag(tiff::tags::Tag::Unknown(crate::exif::TAG_EXIF_IFD), o).map_err(|x| enc(&x))?;
                    }
                    if let Some(o) = gps_off {
                        image.encoder().write_tag(tiff::tags::Tag::Unknown(crate::exif::TAG_GPS_IFD), o).map_err(|x| enc(&x))?;
                    }
                }
                image.write_data(&img.data).map_err(|x| enc(&x))?;
            }
            out = cur.into_inner();
        }
        "bmp" => {
            let mut e = image::codecs::bmp::BmpEncoder::new(&mut out);
            e.encode(&img.data, img.w as u32, img.h as u32, image::ExtendedColorType::Rgb8).map_err(|x| enc(&x))?;
        }
        other => return Err(ImageIoError::Encode(format!("Nieobsługiwany format zapisu: .{other}"))),
    }
    Ok(out)
}

pub fn save(img: &Img, path: &Path, jpeg_quality: u8, tiff_lzw: bool) -> Result<(), ImageIoError> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    let bytes = encode(img, &ext, jpeg_quality, tiff_lzw)?;
    write_atomic(path, &bytes)
}

/// The only way to save a retouch result: saves the image and CARRIES OVER the EXIF metadata from the source file (without dimensions and orientation).
/// The metadata is read from the source file BEFORE the write, so overwriting the original does not lose it. `edit` may add
/// its own fields (e.g. people's names, the program name).
pub fn save_with_metadata(
    img: &Img,
    source: &Path,
    targets: &[PathBuf],
    jpeg_quality: u8,
    tiff_lzw: bool,
    edit: impl Fn(&mut Exif),
) -> Result<(), ImageIoError> {
    let mut exif = Exif::from_file(source).map(|x| x.sanitized()).unwrap_or_default();
    edit(&mut exif);
    for target in targets {
        let ext = target.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
        let bytes = encode_with_exif(img, &ext, jpeg_quality, tiff_lzw, Some(&exif))?;
        write_atomic(target, &bytes)?;
    }
    Ok(())
}
/// Writing through a temporary file next to the target and a rename.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ImageIoError> {
    let tmp = temp_for(path);
    std::fs::write(&tmp, bytes)?;
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Img {
        let mut img = Img::new(40, 30);
        for y in 0..30 {
            for x in 0..40 {
                img.data[(y * 40 + x) * 3..(y * 40 + x) * 3 + 3].copy_from_slice(&[(x * 6) as u8, (y * 8) as u8, 120]);
            }
        }
        img
    }

    #[test]
    fn zapis_i_odczyt_po_polsku_w_sciezce_oraz_lzw_jest_bezstratne() {
        let dir = tempfile::tempdir().unwrap();
        let img = sample();
        for ext in ["png", "tif", "bmp"] {
            let p = dir.path().join(format!("zażółć gęślą {ext}.{ext}"));
            save(&img, &p, 90, true).unwrap();
            assert_eq!(load(&p).unwrap(), img, "format {ext}");
        }
        let p = dir.path().join("a.jpg");
        save(&img, &p, 95, true).unwrap();
        let back = load(&p).unwrap();
        assert_eq!((back.w, back.h), (40, 30));
        // no temporary files
        assert!(std::fs::read_dir(dir.path()).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".retusz_tmp")));
        // LZW is smaller than uncompressed
        let flat = Img::filled(200, 200, [10, 20, 30]);
        assert!(encode(&flat, "tif", 90, true).unwrap().len() < encode(&flat, "tif", 90, false).unwrap().len() / 10);
    }

    #[test]
    fn metadane_przezywaja_retusz_takze_przy_nadpisaniu_oryginalu_i_dla_tiff() {
        use crate::exif::*;
        let dir = tempfile::tempdir().unwrap();
        let mut ex = Exif::default();
        ex.set_ascii(TAG_IMAGE_DESCRIPTION, "Ślub dziadków 1932");
        ex.set_xp(TAG_XP_KEYWORDS, "Żółć Anna; Wróblewski Józef");
        ex.exif.push(Entry { tag: TAG_DATE_TIME_ORIGINAL, typ: 2, count: 20, data: b"1932:06:12 10:00:00\0".to_vec() });
        ex.ifd0.push(Entry { tag: TAG_ORIENTATION, typ: 3, count: 1, data: vec![6, 0] });
        let src = dir.path().join("oryginał.jpg");
        write_atomic(&src, &encode_with_exif(&sample(), "jpg", 90, false, Some(&ex)).unwrap()).unwrap();
        let retouched = Img::filled(30, 40, [50, 60, 70]);
        let tif = dir.path().join("wynik.tif");
        // the result to TIFF and JPEG and OVERWRITING the source
        save_with_metadata(&retouched, &src, &[tif.clone(), src.clone()], 90, true, |x| x.set_ascii(TAG_SOFTWARE, "Genea Foto test"))
            .unwrap();
        for p in [&tif, &src] {
            let back = Exif::from_file(p).unwrap_or_else(|| panic!("brak EXIF w {p:?}"));
            assert_eq!(back.get_ascii(TAG_IMAGE_DESCRIPTION).unwrap(), "Ślub dziadków 1932", "{p:?}");
            assert_eq!(back.get_xp(TAG_XP_KEYWORDS).unwrap(), "Żółć Anna; Wróblewski Józef", "{p:?}");
            assert_eq!(back.original_year(), Some(1932), "{p:?}");
            assert_eq!(back.get_ascii(TAG_SOFTWARE).unwrap(), "Genea Foto test");
            assert!(back.ifd0.iter().all(|e| e.tag != TAG_ORIENTATION), "orientacja nie może być przeniesiona");
            let img = load(p).unwrap();
            assert_eq!((img.w, img.h), (30, 40));
        }
    }

    #[test]
    fn nadpisanie_istniejacego_pliku_dziala() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.png");
        save(&sample(), &p, 90, true).unwrap();
        save(&Img::filled(5, 5, [1, 2, 3]), &p, 90, true).unwrap();
        assert_eq!(load(&p).unwrap().w, 5);
    }
}
