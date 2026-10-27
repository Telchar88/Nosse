//! Genea Foto — aplikacja do retuszu starych zdjęć i skanów (port wersji C# „Retusz zdjęć”).
//! Cały obraz przetwarza `genea-photo-core` (czysty Rust); okno to interfejs z plików HTML/JS w `ui/`.

// Bez okna konsoli w wersji Release (w Debug zostaje — widać w niej komunikaty błędów).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bulkfaces;
mod facecmd;
mod link;
mod queue;
mod scan;
mod session;
mod updates;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use genea_photo_core::exif::{Exif, PhotoMeta};
use genea_photo_core::filters::gauss_gray;
use genea_photo_core::imageio;
use genea_photo_core::pipeline;
use genea_photo_core::settings::{BrushMode, BrushSettings, RetouchSettings};
use genea_photo_core::straighten::{self, RectRel};
use genea_photo_core::{Gray, Img};
use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{Emitter, Manager};

use session::{OutputNames, Session};

pub const PREVIEW_MAX_SIDE: usize = 1800;

pub struct AppState {
    session: Mutex<Session>,
    link: Mutex<Option<link::Link>>,
    queue: queue::QueueStore,
    app_dir: PathBuf,
    batch_cancel: Arc<AtomicBool>,
    updates: updates::Updates,
}

pub type Res<T> = Result<T, String>;

pub fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn jpeg_bytes(img: &Img, q: u8) -> Res<Vec<u8>> {
    imageio::encode(img, "jpg", q, false).map_err(err)
}

// ---------- pliki i katalogi ----------

#[derive(Serialize)]
struct FileEntry {
    name: String,
    path: String,
    size: u64,
}

/// Obrazy z katalogu (bez podkatalogów) w porządku naturalnym.
#[tauri::command]
fn list_dir(dir: String) -> Res<Vec<FileEntry>> {
    let rd = std::fs::read_dir(&dir).map_err(|e| format!("Nie można odczytać katalogu: {e}"))?;
    let mut v: Vec<FileEntry> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter(|e| imageio::is_image_path(&e.path()))
        .map(|e| FileEntry {
            name: e.file_name().to_string_lossy().to_string(),
            path: e.path().to_string_lossy().to_string(),
            size: e.metadata().map(|m| m.len()).unwrap_or(0),
        })
        .collect();
    v.sort_by(|a, b| session::natural_cmp(&a.name, &b.name));
    Ok(v)
}

/// Miniatura pliku do listy (JPEG, dłuższy bok 84 px). Dekoduje cały plik, więc UI woła to leniwie i po kilka naraz.
#[tauri::command]
async fn thumbnail(path: String) -> Res<Response> {
    tauri::async_runtime::spawn_blocking(move || -> Res<Response> {
        let img = imageio::load(Path::new(&path)).map_err(err)?;
        Ok(Response::new(jpeg_bytes(&img.downscaled(84), 80)?))
    })
    .await
    .map_err(err)?
}

#[derive(Serialize)]
struct Opened {
    width: usize,
    height: usize,
    preview_width: usize,
    preview_height: usize,
}

#[derive(Serialize)]
struct StraightenInfo {
    angle: f64,
    crop: RectDto,
    kept_percent: f64,
    worth_straightening: bool,
    worth_cropping: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct RectDto {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl From<RectDto> for RectRel {
    fn from(r: RectDto) -> RectRel {
        RectRel { x: r.x, y: r.y, w: r.w, h: r.h }
    }
}

/// Czy zdjęcie wygląda na skan do wyprostowania/przycięcia (propozycja; nic nie zmienia).
#[tauri::command]
async fn detect_straighten(state: tauri::State<'_, AppState>) -> Res<Option<StraightenInfo>> {
    let full = state.session.lock().map_err(err)?.full_source().ok_or("Brak otwartego zdjęcia.")?;
    let s = tauri::async_runtime::spawn_blocking(move || straighten::detect(&full)).await.map_err(err)?;
    Ok(s.filter(|s| s.anything()).map(|s| StraightenInfo {
        angle: s.angle_deg,
        crop: RectDto { x: s.crop.x, y: s.crop.y, w: s.crop.w, h: s.crop.h },
        kept_percent: s.kept_percent,
        worth_straightening: s.worth_straightening(),
        worth_cropping: s.worth_cropping(),
    }))
}

/// Prostuje ŹRÓDŁO (obraz pełny i podgląd). Zwraca rozmiar podglądu.
#[tauri::command]
async fn apply_straighten(state: tauri::State<'_, AppState>, angle: f64) -> Res<(usize, usize)> {
    let mut s = state.session.lock().map_err(err)?;
    s.straighten(angle);
    s.preview_size().ok_or_else(|| "Brak otwartego zdjęcia.".to_string())
}

/// Przycina ŹRÓDŁO do kadru względnego (współrzędne PO wyprostowaniu). Kasuje ślady pędzla.
#[tauri::command]
async fn apply_crop(state: tauri::State<'_, AppState>, crop: RectDto) -> Res<(usize, usize)> {
    let mut s = state.session.lock().map_err(err)?;
    s.crop(crop.into());
    s.preview_size().ok_or_else(|| "Brak otwartego zdjęcia.".to_string())
}

/// Stan prostowania bieżącego zdjęcia (do kolejki i wsadu): (kąt, kadr).
#[tauri::command]
fn applied_source_ops(state: tauri::State<AppState>) -> Res<(f64, Option<RectDto>)> {
    let s = state.session.lock().map_err(err)?;
    Ok((s.applied_angle, s.applied_crop.map(|r| RectDto { x: r.x, y: r.y, w: r.w, h: r.h })))
}

/// Wczytuje zdjęcie (pełna rozdzielczość + zmniejszony podgląd) i zeruje stan sesji (obrót, pędzel).
#[tauri::command]
async fn open_image(state: tauri::State<'_, AppState>, path: String) -> Res<Opened> {
    let p = PathBuf::from(&path);
    let (full, base) = tauri::async_runtime::spawn_blocking(move || -> Res<(Img, Img)> {
        let full = imageio::load(&p).map_err(err)?;
        let base = full.downscaled(PREVIEW_MAX_SIDE);
        Ok((full, base))
    })
    .await
    .map_err(err)??;
    let mut s = state.session.lock().map_err(err)?;
    let opened = Opened { width: full.w, height: full.h, preview_width: base.w, preview_height: base.h };
    s.open(PathBuf::from(path), full, base);
    Ok(opened)
}

/// Podgląd oryginału (po obrocie) jako JPEG.
#[tauri::command]
fn original_preview(state: tauri::State<AppState>) -> Res<Response> {
    let s = state.session.lock().map_err(err)?;
    let img = s.preview().ok_or("Brak otwartego zdjęcia.")?;
    Ok(Response::new(jpeg_bytes(img, 92)?))
}

/// Wynik retuszu jako JPEG. `full_res` = przetwarzanie w pełnej rozdzielczości (wolniejsze, wierne zapisowi).
/// Wywołanie anuluje poprzednie niedokończone przeliczenie.
#[tauri::command]
async fn render(state: tauri::State<'_, AppState>, settings: RetouchSettings, brush: BrushSettings, full_res: bool) -> Res<Response> {
    let (src, masks, flag) = {
        let mut s = state.session.lock().map_err(err)?;
        s.cancel_running();
        let flag = s.new_job();
        let src = if full_res {
            s.full_rotated().ok_or("Brak otwartego zdjęcia.")?
        } else {
            s.preview().cloned().ok_or("Brak otwartego zdjęcia.")?
        };
        let masks = s.masks_for(src.w, src.h);
        (src, masks, flag)
    };
    let bytes = tauri::async_runtime::spawn_blocking(move || -> Res<Vec<u8>> {
        let out = pipeline::apply(&src, &settings, Some(&masks), &brush, Some(&flag)).map_err(|_| "anulowano".to_string())?;
        jpeg_bytes(&out, 92)
    })
    .await
    .map_err(err)??;
    Ok(Response::new(bytes))
}

/// Opis zdjęcia do okna edycji: z bieżących zmian użytkownika albo z metadanych pliku źródłowego.
#[tauri::command]
fn get_photo_meta(state: tauri::State<AppState>) -> Res<PhotoMeta> {
    let s = state.session.lock().map_err(err)?;
    if let Some(m) = &s.meta_edit {
        return Ok(m.clone());
    }
    let path = s.path().ok_or("Brak otwartego zdjęcia.")?;
    Ok(Exif::from_file(path).map(|x| PhotoMeta::read(&x)).unwrap_or_default())
}

/// Zapamiętuje opis, który trafi do zapisywanego wyniku (plik źródłowy nie jest zmieniany).
#[tauri::command]
fn set_photo_meta(state: tauri::State<AppState>, meta: PhotoMeta) -> Res<()> {
    state.session.lock().map_err(err)?.meta_edit = Some(meta);
    Ok(())
}

#[tauri::command]
fn rotate(state: tauri::State<AppState>, delta: i32) -> Res<i32> {
    let mut s = state.session.lock().map_err(err)?;
    Ok(s.rotate(delta))
}

// ---------- pędzel ----------

#[derive(Deserialize)]
struct Stroke {
    mode: BrushMode,
    /// punkty we współrzędnych podglądu (po obrocie)
    points: Vec<(f32, f32)>,
    radius: f32,
    erase: bool,
}

#[tauri::command]
fn brush_stroke(state: tauri::State<AppState>, stroke: Stroke) -> Res<()> {
    let mut s = state.session.lock().map_err(err)?;
    s.paint(stroke.mode, &stroke.points, stroke.radius, stroke.erase);
    Ok(())
}

#[tauri::command]
fn brush_undo(state: tauri::State<AppState>) -> Res<bool> {
    Ok(state.session.lock().map_err(err)?.undo())
}

#[tauri::command]
fn brush_clear(state: tauri::State<AppState>) -> Res<()> {
    state.session.lock().map_err(err)?.clear_masks();
    Ok(())
}

#[tauri::command]
fn brush_has_marks(state: tauri::State<AppState>) -> Res<bool> {
    Ok(state.session.lock().map_err(err)?.has_marks())
}

/// Przezroczysta nakładka PNG (rozmiar podglądu) z kolorowymi zamalowanymi miejscami każdego trybu.
#[tauri::command]
fn brush_overlay(state: tauri::State<AppState>) -> Res<Response> {
    let s = state.session.lock().map_err(err)?;
    let (w, h) = s.preview().map(|p| (p.w, p.h)).ok_or("Brak otwartego zdjęcia.")?;
    let mut rgba = vec![0u8; w * h * 4];
    for (mode, mask) in s.masks_iter() {
        let tint = match mode {
            BrushMode::Heal => [230, 60, 60],
            BrushMode::Smooth => [60, 140, 230],
            BrushMode::Lighten => [235, 200, 60],
            BrushMode::Darken => [150, 90, 220],
        };
        for i in 0..w * h {
            if mask.data[i] > 0 {
                rgba[i * 4..i * 4 + 3].copy_from_slice(&tint);
                rgba[i * 4 + 3] = rgba[i * 4 + 3].max(((mask.data[i] as u32 * 130) / 255) as u8);
            }
        }
    }
    let mut out = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new_with_quality(
            &mut out,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::NoFilter,
        ),
        &rgba,
        w as u32,
        h as u32,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(err)?;
    Ok(Response::new(out))
}

// ---------- zapis ----------

#[derive(Deserialize, Clone)]
struct SaveOptions {
    dest_dir: String,
    add_suffix: bool,
    also_jpeg: bool,
    jpeg_quality: u8,
    tiff_lzw: bool,
}

#[derive(Serialize)]
struct Saved {
    files: Vec<String>,
    tree: Option<facecmd::TreeSaveReport>,
}

/// `meta` = (opis wpisany przez użytkownika, nazwiska osób) dopisywane do metadanych wyniku.
type MetaEdits = (Option<PhotoMeta>, Option<Vec<String>>);

fn write_outputs(src_path: &Path, result: &Img, o: &SaveOptions, meta: &MetaEdits) -> Res<Vec<String>> {
    let names = OutputNames::build(src_path, Path::new(&o.dest_dir), o.add_suffix, o.also_jpeg);
    std::fs::create_dir_all(&o.dest_dir).map_err(|e| format!("Nie można utworzyć katalogu docelowego: {e}"))?;
    // metadane EXIF źródła zawsze przechodzą do wyniku (także gdy nadpisujemy oryginał); wymiary i orientacja nie
    imageio::save_with_metadata(result, src_path, &names.files, o.jpeg_quality, o.tiff_lzw, |x| {
        if let Some(m) = &meta.0 {
            m.apply(x);
        }
        if let Some(people) = &meta.1 {
            let joined = people.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("; ");
            if joined.is_empty() {
                x.remove(genea_photo_core::exif::TAG_XP_KEYWORDS)
            } else {
                x.set_xp(genea_photo_core::exif::TAG_XP_KEYWORDS, &joined)
            }
        }
        x.set_ascii(genea_photo_core::exif::TAG_SOFTWARE, &format!("Genea Foto {}", env!("CARGO_PKG_VERSION")));
    })
    .map_err(err)?;
    Ok(names.files.iter().map(|t| t.to_string_lossy().to_string()).collect())
}

/// Zapisuje bieżące zdjęcie w pełnej rozdzielczości (obrót, pędzel i retusz).
#[tauri::command]
async fn save_current(
    state: tauri::State<'_, AppState>,
    settings: RetouchSettings,
    brush: BrushSettings,
    options: SaveOptions,
    tree: Option<facecmd::TreeSave>,
) -> Res<Saved> {
    let (path, src, masks, meta, faces_now, preview_dims) = {
        let s = state.session.lock().map_err(err)?;
        let path = s.path().ok_or("Brak otwartego zdjęcia.")?.to_path_buf();
        let src = s.full_rotated().ok_or("Brak otwartego zdjęcia.")?;
        let masks = s.masks_for(src.w, src.h);
        let mut people: Vec<String> = s.people_tags.clone().unwrap_or_default();
        // osoby przypisane do twarzy zawsze trafiają do tagów (bez dubli)
        for f in &s.faces {
            if let Some((_, label)) = &f.person {
                if !people.contains(label) {
                    people.push(label.clone());
                }
            }
        }
        let tags = if s.people_tags.is_some() || !people.is_empty() { Some(people) } else { None };
        (path, src, masks, (s.meta_edit.clone(), tags), s.faces.clone(), s.preview_size().unwrap_or((1, 1)))
    };
    let tags_text = meta.1.clone().unwrap_or_default().join("; ");
    let (files, out_dims) = tauri::async_runtime::spawn_blocking(move || -> Res<(Vec<String>, (usize, usize))> {
        let out = pipeline::apply(&src, &settings, Some(&masks), &brush, None).map_err(|_| "anulowano".to_string())?;
        let dims = (out.w, out.h);
        Ok((write_outputs(&path, &out, &options, &meta)?, dims))
    })
    .await
    .map_err(err)??;
    // kopie do folderów osób i ramki twarzy — dopiero po zapisie plików wynikowych (z tagami)
    let tree_report = match &tree {
        Some(ts) => {
            Some(facecmd::copy_to_tree(&state, &files, ts, &tags_text, &faces_now, preview_dims.0, preview_dims.1, out_dims.0, out_dims.1)?)
        }
        None => None,
    };
    Ok(Saved { files, tree: tree_report })
}

/// „Zapisz jako…”: to samo co zwykły zapis (pełna rozdzielczość, obrót, pędzel, metadane), ale do wskazanego pliku. NIE kopiuje niczego do
/// drzewa i nie oznacza zdjęcia jako zapisanego — to jednorazowy eksport obok zwykłego obiegu.
#[tauri::command]
async fn save_as(
    state: tauri::State<'_, AppState>,
    settings: RetouchSettings,
    brush: BrushSettings,
    path: String,
    jpeg_quality: u8,
    tiff_lzw: bool,
) -> Res<String> {
    let (src_path, src, masks, meta) = {
        let s = state.session.lock().map_err(err)?;
        let p = s.path().ok_or("Brak otwartego zdjęcia.")?.to_path_buf();
        let src = s.full_rotated().ok_or("Brak otwartego zdjęcia.")?;
        let masks = s.masks_for(src.w, src.h);
        let people = s.people_tags.clone().map(|v| v.iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>());
        (p, src, masks, (s.meta_edit.clone(), people))
    };
    tauri::async_runtime::spawn_blocking(move || -> Res<String> {
        let mut target = PathBuf::from(&path);
        if target.extension().is_none() {
            target.set_extension("jpg");
        }
        let out = pipeline::apply(&src, &settings, Some(&masks), &brush, None).map_err(|_| "anulowano".to_string())?;
        imageio::save_with_metadata(&out, &src_path, std::slice::from_ref(&target), jpeg_quality, tiff_lzw, |x| {
            if let Some(m) = &meta.0 {
                m.apply(x);
            }
            if let Some(people) = &meta.1 {
                if people.is_empty() {
                    x.remove(genea_photo_core::exif::TAG_XP_KEYWORDS)
                } else {
                    x.set_xp(genea_photo_core::exif::TAG_XP_KEYWORDS, &people.join("; "))
                }
            }
            x.set_ascii(genea_photo_core::exif::TAG_SOFTWARE, &format!("Genea Foto {}", env!("CARGO_PKG_VERSION")));
        })
        .map_err(err)?;
        Ok(target.to_string_lossy().to_string())
    })
    .await
    .map_err(err)?
}

#[derive(Deserialize)]
struct BatchJob {
    path: String,
    settings: RetouchSettings,
    /// obrót (wielokrotność 90°) stosowany do tego pliku
    rotation: i32,
    /// wyprostowanie i kadr źródła (kolejność kontraktu: najpierw kąt i kadr, POTEM obrót 90°, POTEM retusz)
    #[serde(default)]
    angle: f64,
    #[serde(default)]
    crop: Option<RectDto>,
}

#[derive(Serialize, Clone)]
struct BatchProgress {
    index: usize,
    total: usize,
    path: String,
    ok: bool,
    message: String,
}

/// Przetwarzanie wsadowe w tle; postęp przez zdarzenia `batch-progress`, koniec: `batch-done`.
#[tauri::command]
fn batch_start<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<AppState>,
    jobs: Vec<BatchJob>,
    options: SaveOptions,
) -> Res<()> {
    let cancel = state.batch_cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    std::thread::spawn(move || {
        let total = jobs.len();
        let mut failed = 0usize;
        for (i, job) in jobs.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let path = PathBuf::from(&job.path);
            let r = (|| -> Res<()> {
                let img = imageio::load(&path).map_err(err)?;
                let img = if job.angle.abs() > 0.0 || job.crop.is_some() {
                    straighten::apply(&img, job.angle, job.crop.map(Into::into))
                } else {
                    img
                };
                let img = img.rotated(job.rotation);
                let out = pipeline::apply(&img, &job.settings, None, &BrushSettings::default(), Some(&cancel))
                    .map_err(|_| "anulowano".to_string())?;
                write_outputs(&path, &out, &options, &(None, None))?;
                Ok(())
            })();
            if r.is_err() {
                failed += 1;
            }
            let _ = app.emit(
                "batch-progress",
                BatchProgress { index: i + 1, total, path: job.path, ok: r.is_ok(), message: r.err().unwrap_or_default() },
            );
        }
        let _ =
            app.emit("batch-done", serde_json::json!({ "total": total, "failed": failed, "cancelled": cancel.load(Ordering::Relaxed) }));
    });
    Ok(())
}

// ---------- kolejka ----------

fn now_text() -> String {
    // znacznik czasu bez dodatkowych zależności: sekundy od epoki (czytelny zapis robi interfejs)
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs().to_string()).unwrap_or_default()
}

#[tauri::command]
fn queue_list(state: tauri::State<AppState>) -> Vec<queue::QueueItem> {
    state.queue.load_existing()
}

/// Dodaje albo aktualizuje wpis kolejki. Zdjęcie ze śladami pędzla NIE trafia do kolejki (maski nie mieszczą się w JSON).
#[tauri::command]
fn queue_put(state: tauri::State<AppState>, item: queue::QueueItem) -> Res<()> {
    if state.session.lock().map_err(err)?.has_marks() {
        return Err("brush".into());
    }
    state.queue.upsert(item, &now_text())
}

#[tauri::command]
fn queue_remove(state: tauri::State<AppState>, paths: Vec<String>) -> Res<usize> {
    state.queue.remove(&paths)
}

/// Opis wpisany przez użytkownika dla bieżącego zdjęcia (None = niczego nie zmieniał).
#[tauri::command]
fn get_meta_edit(state: tauri::State<AppState>) -> Res<Option<PhotoMeta>> {
    Ok(state.session.lock().map_err(err)?.meta_edit.clone())
}

fn process_queue_item(state: &AppState, item: &queue::QueueItem, options: &SaveOptions, cancel: &AtomicBool) -> Res<()> {
    let path = PathBuf::from(&item.source_file);
    let img = imageio::load(&path).map_err(err)?;
    let img =
        if item.angle.abs() > 0.0 || item.crop.is_some() { straighten::apply(&img, item.angle, item.crop.map(Into::into)) } else { img };
    let img = img.rotated(item.rotation);
    let out = pipeline::apply(&img, &item.settings, None, &BrushSettings::default(), Some(cancel)).map_err(|_| "anulowano".to_string())?;
    let tags: Vec<String> = item.people.iter().map(|p| p.tag.clone()).collect();
    let tags_text = tags.join("; ");
    let meta: MetaEdits = (item.meta.clone(), if tags.is_empty() { None } else { Some(tags) });
    let files = write_outputs(&path, &out, options, &meta)?;
    if item.copy_to_tree && !item.people.is_empty() {
        let ts = facecmd::TreeSave {
            tree_id: item.tree_id.as_deref().and_then(|t| uuid::Uuid::parse_str(t).ok()),
            person_ids: item.people.iter().filter_map(|p| uuid::Uuid::parse_str(&p.id).ok()).collect(),
            copy_what: item.copy_what.clone(),
            kind: item.kind.clone(),
            on_conflict: "keep".into(),
        };
        let r = facecmd::copy_to_tree(state, &files, &ts, &tags_text, &[], 1, 1, 1, 1)?;
        if !r.failed.is_empty() {
            return Err(format!("Kopiowanie do osób: {}", r.failed.join("; ")));
        }
    }
    Ok(())
}

/// Przetwarza całą kolejkę w tle (każde zdjęcie własnymi ustawieniami); postęp jak przy zwykłym wsadzie.
#[tauri::command]
fn queue_run<R: tauri::Runtime>(app: tauri::AppHandle<R>, state: tauri::State<AppState>, options: SaveOptions) -> Res<usize> {
    let items = state.queue.load_existing();
    if items.is_empty() {
        return Err("Kolejka jest pusta.".into());
    }
    let cancel = state.batch_cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    let total = items.len();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let mut failed = 0usize;
        for (i, item) in items.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let r = process_queue_item(&state, &item, &options, &cancel);
            match &r {
                Ok(()) => {
                    let _ = state.queue.remove(std::slice::from_ref(&item.source_file));
                }
                Err(_) => failed += 1,
            }
            let _ = app.emit(
                "batch-progress",
                BatchProgress { index: i + 1, total, path: item.source_file.clone(), ok: r.is_ok(), message: r.err().unwrap_or_default() },
            );
        }
        let _ =
            app.emit("batch-done", serde_json::json!({ "total": total, "failed": failed, "cancelled": cancel.load(Ordering::Relaxed) }));
    });
    Ok(total)
}

#[tauri::command]
fn batch_cancel(state: tauri::State<AppState>) {
    state.batch_cancel.store(true, Ordering::Relaxed);
}

// ---------- ustawienia i presety (JSON w katalogu danych aplikacji) ----------

fn read_json(path: &Path) -> serde_json::Value {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(serde_json::Value::Null)
}

fn write_json(path: &Path, v: &serde_json::Value) -> Res<()> {
    let bytes = serde_json::to_vec_pretty(v).map_err(err)?;
    imageio::write_atomic(path, &bytes).map_err(err)
}

#[tauri::command]
fn get_settings(state: tauri::State<AppState>) -> serde_json::Value {
    read_json(&state.app_dir.join("ustawienia.json"))
}

#[tauri::command]
fn set_settings(state: tauri::State<AppState>, value: serde_json::Value) -> Res<()> {
    write_json(&state.app_dir.join("ustawienia.json"), &value)
}

/// Presety wbudowane + zapisane przez użytkownika (te o tej samej nazwie zastępują wbudowane przy odczycie).
#[tauri::command]
fn builtin_presets() -> Vec<RetouchSettings> {
    RetouchSettings::built_in()
}

#[tauri::command]
fn get_presets(state: tauri::State<AppState>) -> Vec<RetouchSettings> {
    let mut list = RetouchSettings::built_in();
    if let Ok(user) = serde_json::from_value::<Vec<RetouchSettings>>(read_json(&state.app_dir.join("presety.json"))) {
        for p in user {
            list.retain(|x| !x.name.eq_ignore_ascii_case(&p.name));
            list.push(p);
        }
    }
    list
}

/// Zapisuje wyłącznie presety spoza wbudowanych (wpis o nazwie wbudowanego by przepadł).
#[tauri::command]
fn save_user_presets(state: tauri::State<AppState>, presets: Vec<RetouchSettings>) -> Res<()> {
    let built: Vec<String> = RetouchSettings::built_in().into_iter().map(|p| p.name.to_lowercase()).collect();
    let user: Vec<&RetouchSettings> = presets.iter().filter(|p| !built.contains(&p.name.to_lowercase())).collect();
    write_json(&state.app_dir.join("presety.json"), &serde_json::to_value(user).map_err(err)?)
}

#[derive(Serialize)]
struct Info {
    version: &'static str,
    app_dir: String,
}

#[tauri::command]
fn info(state: tauri::State<AppState>) -> Info {
    Info { version: env!("CARGO_PKG_VERSION"), app_dir: state.app_dir.to_string_lossy().to_string() }
}

#[allow(dead_code)]
fn _keep(_: HashMap<u8, u8>, _: &Gray) {
    let _ = gauss_gray;
}

// ---------- skanowanie (WIA) ----------

#[tauri::command]
async fn scan_list() -> Res<Vec<scan::ScannerInfo>> {
    tauri::async_runtime::spawn_blocking(|| scan::on_sta(scan::list_scanners)).await.map_err(err)?
}

#[tauri::command]
async fn scan_max_dpi(device_id: String) -> Res<i32> {
    tauri::async_runtime::spawn_blocking(move || scan::on_sta(move || scan::max_dpi(&device_id))).await.map_err(err)?
}

#[derive(Serialize)]
struct ScanDone {
    path: Option<String>,
}

fn finish_scan(bmp: &Path, o: &scan::ScanOptions, meta: Option<PhotoMeta>) -> Res<String> {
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
    exif.set_ascii(genea_photo_core::exif::TAG_SOFTWARE, &format!("Genea Foto {}", env!("CARGO_PKG_VERSION")));
    let bytes = imageio::encode_with_exif(&img, ext, o.jpeg_quality, o.tiff_lzw, Some(&exif)).map_err(err)?;
    imageio::write_atomic(&target, &bytes).map_err(err)?;
    Ok(target.to_string_lossy().to_string())
}

fn temp_bmp() -> String {
    std::env::temp_dir().join(format!("genea_skan_{}.bmp", now_text())).to_string_lossy().to_string()
}

fn today_text() -> String {
    // data lokalna bez zależności: dni od epoki → rrrr-mm-dd (UTC wystarcza do nazwy serii)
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

/// Skanuje (ustawienia z okna) i zapisuje plik w katalogu źródłowym; trwa kilkanaście sekund, więc w osobnym wątku.
#[tauri::command]
async fn scan_run(options: scan::ScanOptions, meta: Option<PhotoMeta>) -> Res<ScanDone> {
    tauri::async_runtime::spawn_blocking(move || -> Res<ScanDone> {
        let tmp = temp_bmp();
        let o = options.clone();
        let t2 = tmp.clone();
        let r = scan::on_sta(move || scan::scan_to_bmp(&o, &t2));
        let out = r.and_then(|_| finish_scan(Path::new(&tmp), &options, meta));
        let _ = std::fs::remove_file(&tmp);
        out.map(|p| ScanDone { path: Some(p) })
    })
    .await
    .map_err(err)?
}

/// Skanowanie przez standardowe okno Windows (własne ustawienia i podgląd); `path: null` = rezygnacja.
#[tauri::command]
async fn scan_dialog(options: scan::ScanOptions, meta: Option<PhotoMeta>) -> Res<ScanDone> {
    tauri::async_runtime::spawn_blocking(move || -> Res<ScanDone> {
        let tmp = temp_bmp();
        let t2 = tmp.clone();
        let got = scan::on_sta(move || scan::scan_with_windows_dialog(&t2))?;
        if !got {
            return Ok(ScanDone { path: None });
        }
        let out = finish_scan(Path::new(&tmp), &options, meta);
        let _ = std::fs::remove_file(&tmp);
        out.map(|p| ScanDone { path: Some(p) })
    })
    .await
    .map_err(err)?
}

#[tauri::command]
fn scan_default_prefix() -> String {
    scan::default_prefix(&today_text())
}

/// Lista WSZYSTKICH poleceń udostępnianych interfejsowi - wspólna dla `main()` i testów IPC (`ipc_tests`).
macro_rules! all_commands {
    () => {
        tauri::generate_handler![
            $crate::updates::update_startup,
            $crate::updates::update_settings,
            $crate::updates::update_set_auto,
            $crate::updates::update_skip,
            $crate::updates::update_check,
            $crate::updates::update_install,
            $crate::updates::update_cancel,
            $crate::updates::update_restart,
            $crate::updates::quit_app,
            $crate::facecmd::faces_memory_list,
            $crate::facecmd::faces_memory_delete,
            $crate::facecmd::link_open,
            $crate::facecmd::link_close,
            $crate::facecmd::link_persons,
            $crate::facecmd::link_create_person,
            $crate::facecmd::faces_detect,
            $crate::facecmd::faces_list,
            $crate::facecmd::faces_suggest,
            $crate::facecmd::faces_assign,
            $crate::facecmd::faces_unassign,
            $crate::facecmd::faces_reject,
            $crate::facecmd::set_people_tags,
            $crate::facecmd::resolve_conflicts,
            $crate::bulkfaces::seed_scan,
            $crate::bulkfaces::seed_apply,
            $crate::bulkfaces::unknown_scan,
            $crate::bulkfaces::unknown_apply,
            $crate::bulkfaces::face_crop,
            $crate::facecmd::year_of_text,
            $crate::save_as,
            $crate::thumbnail,
            $crate::scan_list,
            $crate::scan_max_dpi,
            $crate::scan_run,
            $crate::scan_dialog,
            $crate::scan_default_prefix,
            $crate::queue_list,
            $crate::queue_put,
            $crate::queue_remove,
            $crate::queue_run,
            $crate::get_meta_edit,
            $crate::list_dir,
            $crate::get_photo_meta,
            $crate::set_photo_meta,
            $crate::open_image,
            $crate::detect_straighten,
            $crate::apply_straighten,
            $crate::apply_crop,
            $crate::applied_source_ops,
            $crate::original_preview,
            $crate::render,
            $crate::rotate,
            $crate::brush_stroke,
            $crate::brush_undo,
            $crate::brush_clear,
            $crate::brush_has_marks,
            $crate::brush_overlay,
            $crate::save_current,
            $crate::batch_start,
            $crate::batch_cancel,
            $crate::get_settings,
            $crate::set_settings,
            $crate::get_presets,
            $crate::builtin_presets,
            $crate::save_user_presets,
            $crate::info
        ]
    };
}

#[cfg(test)]
mod ipc_tests;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let app_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&app_dir)?;
            app.manage(AppState {
                session: Mutex::new(Session::default()),
                link: Mutex::new(None),
                queue: queue::QueueStore { file: app_dir.join("kolejka.json") },
                app_dir,
                batch_cancel: Arc::new(AtomicBool::new(false)),
                updates: updates::Updates::default(),
            });
            Ok(())
        })
        .invoke_handler(all_commands!())
        .run(tauri::generate_context!())
        .expect("błąd uruchamiania aplikacji Genea Foto");
}
