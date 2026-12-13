// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Scanning commands (WIA): the list of scanners, scan to a file, the scanner dialog.

use nosse_core::AppError;
use std::path::Path;

use nosse_photo_core::exif::{Exif, PhotoMeta};
use nosse_photo_core::imageio;
use serde::Serialize;

use crate::batchqueue::now_text;
use crate::{err, scan, Res};

#[tauri::command]
pub async fn scan_list() -> Res<Vec<scan::ScannerInfo>> {
    tauri::async_runtime::spawn_blocking(|| scan::on_sta(scan::list_scanners)).await.map_err(err)?.map_err(AppError::from)
}

#[tauri::command]
pub async fn scan_max_dpi(device_id: String) -> Res<i32> {
    tauri::async_runtime::spawn_blocking(move || scan::on_sta(move || scan::max_dpi(&device_id)))
        .await
        .map_err(err)?
        .map_err(AppError::from)
}

#[derive(Serialize, Default)]
pub struct ScanDone {
    path: Option<String>,
    /// the resolution written into the file (`None` = unknown, nothing written)
    dpi: Option<i32>,
}

/// Writes the scan to its target file. `reported_dpi` — what the driver said it used; the BMP header written by WIA wins,
/// because it describes the pixels we actually got. Returns the path and the resolution stored in the file.
pub fn finish_scan(bmp: &Path, o: &scan::ScanOptions, meta: Option<PhotoMeta>, reported_dpi: Option<i32>) -> Res<(String, Option<i32>)> {
    let raw = std::fs::read(bmp).map_err(err)?;
    let dpi = scan::bmp_dpi(&raw).or(reported_dpi);
    drop(raw);
    let img = imageio::load(bmp).map_err(err)?;
    let ext = scan::extension_of(&o.format);
    let target = scan::next_file_path(
        Path::new(&o.dir),
        &if o.prefix.trim().is_empty() { scan::default_prefix(&today_text()) } else { o.prefix.clone() },
        ext,
        &now_text(),
    );
    std::fs::create_dir_all(&o.dir).map_err(|e| format!("Nie można utworzyć katalogu skanów: {e}"))?;
    let mut exif = Exif::default();
    if let Some(m) = &meta {
        m.apply(&mut exif);
    }
    exif.set_ascii(nosse_photo_core::exif::TAG_SOFTWARE, &format!("Nosse Foto {}", env!("CARGO_PKG_VERSION")));
    if let Some(d) = dpi {
        exif.set_resolution(d as u32);
    }
    let bytes = imageio::encode_with_exif(&img, ext, o.jpeg_quality, o.tiff_lzw, Some(&exif)).map_err(err)?;
    imageio::write_atomic(&target, &bytes).map_err(err)?;
    Ok((target.to_string_lossy().to_string(), dpi))
}

pub fn temp_bmp() -> String {
    std::env::temp_dir().join(format!("nosse_skan_{}.bmp", now_text())).to_string_lossy().to_string()
}

pub fn today_text() -> String {
    // a local date with no dependencies: days since the epoch → yyyy-mm-dd (UTC is enough for a series name)
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Scans (settings from the window) and writes a file in the source directory; takes a dozen or so seconds, so in a separate thread.
#[tauri::command]
pub async fn scan_run(options: scan::ScanOptions, meta: Option<PhotoMeta>) -> Res<ScanDone> {
    tauri::async_runtime::spawn_blocking(move || -> Res<ScanDone> {
        let tmp = temp_bmp();
        let o = options.clone();
        let t2 = tmp.clone();
        let r = scan::on_sta(move || scan::scan_to_bmp(&o, &t2));
        let out = r.and_then(|used| finish_scan(Path::new(&tmp), &options, meta, used).map_err(|e| e.to_string()));
        let _ = std::fs::remove_file(&tmp);
        out.map(|(p, dpi)| ScanDone { path: Some(p), dpi }).map_err(AppError::from)
    })
    .await
    .map_err(err)?
}

/// Scanning through the standard Windows dialog (its own settings and preview); `path: null` = cancelled.
#[tauri::command]
pub async fn scan_dialog(options: scan::ScanOptions, meta: Option<PhotoMeta>) -> Res<ScanDone> {
    tauri::async_runtime::spawn_blocking(move || -> Res<ScanDone> {
        let tmp = temp_bmp();
        let t2 = tmp.clone();
        let got = scan::on_sta(move || scan::scan_with_windows_dialog(&t2))?;
        if !got {
            return Ok(ScanDone::default());
        }
        // the Windows dialog has its own resolution setting — only the BMP header can tell what it was
        let out = finish_scan(Path::new(&tmp), &options, meta, None);
        let _ = std::fs::remove_file(&tmp);
        out.map(|(p, dpi)| ScanDone { path: Some(p), dpi })
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn scan_default_prefix() -> String {
    scan::default_prefix(&today_text())
}
