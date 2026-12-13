// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Nosse Foto command tests through the REAL Tauri IPC (a mock runtime, temporary directories): what the UI does, without a window.
//! Images are created in the test; face recognition (needs the SFace model) and scanning (WIA hardware) are not invoked here.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
use tauri::webview::InvokeRequest;

use crate::session::Session;
use crate::{queue, updates, AppState};

/// The origin the bundled UI is served from. Tauri treats requests from any other origin as remote and rejects
/// app commands for them, so the tests must use the platform's own scheme: WebView2 serves `http://tauri.localhost`,
/// WebKitGTK and WKWebView use the `tauri://` custom protocol.
#[cfg(windows)]
const LOCAL_ORIGIN: &str = "http://tauri.localhost";
#[cfg(not(windows))]
const LOCAL_ORIGIN: &str = "tauri://localhost";

struct Harness {
    _app: tauri::App<tauri::test::MockRuntime>,
    webview: tauri::WebviewWindow<tauri::test::MockRuntime>,
    dir: tempfile::TempDir,
}

impl Harness {
    fn new() -> Harness {
        let dir = tempfile::tempdir().unwrap();
        // the layout as in an installation: the Nosse Foto directory next to the Nosse directory (with the database), hence `nosse_dirs`
        let app_dir = dir.path().join("pl.nosse.foto");
        std::fs::create_dir_all(&app_dir).unwrap();
        let state = AppState {
            session: Mutex::new(Session::default()),
            link: Mutex::new(None),
            queue: queue::QueueStore { file: app_dir.join("kolejka.json") },
            app_dir,
            batch_cancel: Arc::new(AtomicBool::new(false)),
            updates: updates::Updates::default(),
        };
        let app = mock_builder().invoke_handler(all_commands!()).manage(state).build(mock_context(noop_assets())).unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
        Harness { _app: app, webview, dir }
    }

    fn raw(&self, cmd: &str, args: Value) -> Result<InvokeResponseBody, Value> {
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: LOCAL_ORIGIN.parse().unwrap(),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        get_ipc_response(&self.webview, request)
    }

    fn call(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        self.raw(cmd, args).map(|b| b.deserialize::<Value>().unwrap())
    }

    fn ok(&self, cmd: &str, args: Value) -> Value {
        self.call(cmd, args.clone()).unwrap_or_else(|e| panic!("{cmd}({args}) zwróciło błąd: {e}"))
    }

    /// Commands returning bytes (a JPEG preview).
    fn bytes(&self, cmd: &str, args: Value) -> Vec<u8> {
        match self.raw(cmd, args.clone()).unwrap_or_else(|e| panic!("{cmd}({args}) zwróciło błąd: {e}")) {
            InvokeResponseBody::Raw(v) => v,
            InvokeResponseBody::Json(s) => panic!("{cmd}: oczekiwano bajtów, jest JSON: {s}"),
        }
    }

    /// A test photo (a gradient with a bright square) saved as JPEG.
    fn make_photo(&self, name: &str) -> PathBuf {
        let mut img = image::RgbImage::new(240, 180);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgb([(x * 255 / 240) as u8, (y * 255 / 180) as u8, 120]);
        }
        for y in 60..110 {
            for x in 80..150 {
                img.put_pixel(x, y, image::Rgb([240, 240, 230]));
            }
        }
        let path = self.dir.path().join(name);
        img.save(&path).unwrap();
        path
    }
}

fn is_jpeg(b: &[u8]) -> bool {
    b.len() > 4 && b[0] == 0xFF && b[1] == 0xD8
}

#[test]
fn interfejs_wywoluje_wylacznie_istniejace_polecenia() {
    let main = include_str!("main.rs");
    let a = main.find("tauri::generate_handler![").unwrap();
    let b = main[a..].find(']').unwrap() + a;
    let registered: std::collections::BTreeSet<String> = main[a..b]
        .lines()
        .map(|l| l.trim().trim_end_matches(',').rsplit("::").next().unwrap_or("").to_string())
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .collect();
    assert!(registered.len() > 50, "nie udało się odczytać listy poleceń ({})", registered.len());

    let js_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui").join("js");
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(&js_dir).unwrap().flatten() {
        let text = std::fs::read_to_string(entry.path()).unwrap();
        for prefix in ["invoke(\"", "call(\""] {
            let mut rest = text.as_str();
            while let Some(i) = rest.find(prefix) {
                let tail = &rest[i + prefix.len()..];
                let name: String = tail.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                if !name.is_empty() && !registered.contains(&name) {
                    missing.push(format!("{} -> {name}", entry.file_name().to_string_lossy()));
                }
                rest = tail;
            }
        }
    }
    assert!(missing.is_empty(), "interfejs wywołuje polecenia, których nie ma w programie: {missing:?}");
}

#[test]
fn informacje_ustawienia_i_presety() {
    let h = Harness::new();
    assert_eq!(h.ok("info", json!({}))["version"], json!(env!("CARGO_PKG_VERSION")));
    assert!(h.ok("builtin_presets", json!({})).as_array().unwrap().len() >= 3);
    h.ok("set_settings", json!({ "value": { "lang": "pl", "last": { "denoise": 30 } } }));
    assert_eq!(h.ok("get_settings", json!({}))["lang"], json!("pl"));
    // a user preset: write and read
    let mut p = h.ok("builtin_presets", json!({}))[0].clone();
    p["name"] = json!("Mój preset");
    h.ok("save_user_presets", json!({ "presets": [p] }));
    let all = h.ok("get_presets", json!({}));
    assert!(all.as_array().unwrap().iter().any(|x| x["name"] == json!("Mój preset")), "{all}");
    assert!(h.call("nie_ma_takiego", json!({})).is_err());
}

#[test]
fn otwarcie_podglad_retusz_obrot_i_pedzel() {
    let h = Harness::new();
    let photo = h.make_photo("a.jpg");
    let dir = photo.parent().unwrap().to_string_lossy().to_string();
    let files = h.ok("list_dir", json!({ "dir": dir }));
    assert_eq!(files.as_array().unwrap().len(), 1);

    let opened = h.ok("open_image", json!({ "path": photo.to_string_lossy() }));
    assert_eq!((opened["width"].as_u64(), opened["height"].as_u64()), (Some(240), Some(180)));
    assert!(is_jpeg(&h.bytes("original_preview", json!({}))));

    let settings = serde_json::to_value(nosse_photo_core::settings::RetouchSettings::default()).unwrap();
    let brush = serde_json::to_value(nosse_photo_core::settings::BrushSettings::default()).unwrap();
    let before = h.bytes("render", json!({ "settings": settings, "brush": brush, "fullRes": false }));
    assert!(is_jpeg(&before));

    // a 90° rotation swaps the preview's dimensions
    assert_eq!(h.ok("rotate", json!({ "delta": 90 })), json!(90));
    let after = h.bytes("render", json!({ "settings": settings, "brush": brush, "fullRes": false }));
    assert!(is_jpeg(&after) && after != before);

    // the brush: a stroke, undo, clear
    assert_eq!(h.ok("brush_has_marks", json!({})), json!(false));
    h.ok("brush_stroke", json!({ "stroke": { "mode": "Heal", "points": [[20.0, 20.0], [40.0, 30.0]], "radius": 6.0, "erase": false } }));
    assert_eq!(h.ok("brush_has_marks", json!({})), json!(true));
    assert_eq!(h.ok("brush_undo", json!({})), json!(true));
    h.ok("brush_clear", json!({}));

    // a bad file gives an error, not a panic
    assert!(h.call("open_image", json!({ "path": h.dir.path().join("brak.jpg").to_string_lossy() })).is_err());
}

#[test]
fn zapis_zachowuje_metadane_i_dopisuje_opis() {
    let h = Harness::new();
    let photo = h.make_photo("b.jpg");
    h.ok("open_image", json!({ "path": photo.to_string_lossy() }));
    h.ok(
        "set_photo_meta",
        json!({ "meta": { "title": "Ślub dziadków", "description": "Przed kościołem", "keywords": "Jan Wróblewski; Anna Żółć", "place": "Lipnica", "author": "Fotograf", "date_text": "1935", "comment": "" } }),
    );
    let dest = h.dir.path().join("wyniki");
    let settings = serde_json::to_value(nosse_photo_core::settings::RetouchSettings::default()).unwrap();
    let brush = serde_json::to_value(nosse_photo_core::settings::BrushSettings::default()).unwrap();
    let saved = h.ok(
        "save_current",
        json!({
            "settings": settings, "brush": brush,
            "options": { "dest_dir": dest.to_string_lossy(), "add_suffix": true, "also_jpeg": false, "jpeg_quality": 90, "tiff_lzw": false },
            "tree": null
        }),
    );
    let files = saved["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{saved}");
    let out = PathBuf::from(files[0].as_str().unwrap());
    assert!(out.file_name().unwrap().to_string_lossy().contains("_retusz"));
    assert!(is_jpeg(&std::fs::read(&out).unwrap()));
    // the description landed in the file (Polish characters safe), and the original was not changed
    let meta = nosse_photo_core::exif::PhotoMeta::read(&nosse_photo_core::exif::Exif::from_file(&out).expect("wynik ma EXIF"));
    assert_eq!(
        (meta.title.as_str(), meta.keywords.as_str(), meta.place.as_str()),
        ("Ślub dziadków", "Jan Wróblewski; Anna Żółć", "Lipnica")
    );
    assert!(nosse_photo_core::exif::Exif::from_file(&photo).is_none_or(|x| nosse_photo_core::exif::PhotoMeta::read(&x).title.is_empty()));

    // "Save as" to a given file
    let target = h.dir.path().join("inny.jpg");
    h.ok("save_as", json!({ "settings": settings, "brush": brush, "path": target.to_string_lossy(), "jpegQuality": 85, "tiffLzw": false }));
    assert!(is_jpeg(&std::fs::read(&target).unwrap()));
}

#[test]
fn kolejka_dodawanie_aktualizacja_i_usuwanie() {
    let h = Harness::new();
    let photo = h.make_photo("c.jpg");
    let item = |name: &str| {
        let mut it =
            serde_json::to_value(queue::QueueItem { source_file: photo.to_string_lossy().to_string(), ..Default::default() }).unwrap();
        it["settings"]["name"] = json!(name);
        it
    };
    h.ok("queue_put", json!({ "item": item("pierwszy") }));
    h.ok("queue_put", json!({ "item": item("drugi") })); // the same file = an entry update
    let list = h.ok("queue_list", json!({}));
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["settings"]["name"], json!("drugi"));
    assert_eq!(h.ok("queue_remove", json!({ "paths": [photo.to_string_lossy()] })), json!(1));
    assert!(h.ok("queue_list", json!({})).as_array().unwrap().is_empty());
}

#[test]
fn polaczenie_z_baza_osoby_i_drzewo_spoza_rodziny() {
    let h = Harness::new();
    let st = h.ok("link_open", json!({}));
    assert_eq!(st["ok"], json!(true), "{st}");
    // the database was created alongside (shared with Nosse) and is empty
    assert!(h.dir.path().join("pl.nosse.app").join("genea.sqlite").is_file());
    assert!(st["trees"].as_array().unwrap().is_empty());

    let created = h.ok(
        "link_create_person",
        json!({ "person": { "first_name": "Józef", "last_name": "Sąsiad", "maiden_name": "", "gender": "Male", "birth_year": 1920, "notes": "" }, "treeId": null, "outside": true }),
    );
    let pid = created[0]["id"].clone();
    let tree_id = created[1].clone();
    let persons = h.ok("link_persons", json!({ "treeId": tree_id }));
    assert_eq!(persons.as_array().unwrap().len(), 1);
    assert_eq!(persons[0]["id"], pid);
    // the person's folder was created in Nosse's data directory (the tree folder name = the tree name)
    assert!(h
        .dir
        .path()
        .join("pl.nosse.app")
        .join("Osoby spoza rodziny")
        .join("Sąsiad")
        .join("Sąsiad_Józef_1920")
        .join("zdjecia")
        .is_dir());
}
