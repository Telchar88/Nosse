// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Command tests through the REAL Tauri IPC (a mock runtime, a temporary database): what the UI does, without a window.
//! They check what unit tests do not catch: argument names (JS `treeId` ↔ Rust `tree_id`), JSON serialization
//! and whole flows (tree → person → family → files → backups).

use std::path::Path;

use serde_json::{json, Value};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
use tauri::webview::InvokeRequest;

use crate::{updates, AppState};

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
        Harness::with(|_| {})
    }

    fn with(change: impl FnOnce(&mut AppState)) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("dane");
        let default_dir = dir.path().join("app");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&default_dir).unwrap();
        let db = nosse_db::Db::open(&data_dir.join("genea.sqlite")).unwrap();
        let mut state = AppState {
            db: std::sync::Mutex::new(db),
            db_dir: data_dir.clone(),
            data_dir,
            default_dir,
            startup_warning: None,
            db_newer: None,
            rolled_back: None,
            updates: updates::Updates::default(),
            first_run: None,
            missing_db: None,
        };
        change(&mut state);
        let app = mock_builder().invoke_handler(all_commands!()).manage(state).build(mock_context(noop_assets())).unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
        Harness { _app: app, webview, dir }
    }

    /// Calling a command the way the UI does: a name + a JSON object with camelCase arguments.
    fn call(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: LOCAL_ORIGIN.parse().unwrap(),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        get_ipc_response(&self.webview, request).map(|b| b.deserialize::<Value>().unwrap())
    }

    fn ok(&self, cmd: &str, args: Value) -> Value {
        self.call(cmd, args.clone()).unwrap_or_else(|e| panic!("{cmd}({args}) zwróciło błąd: {e}"))
    }

    fn data_dir(&self) -> std::path::PathBuf {
        self.dir.path().join("dane")
    }
}

fn person_json(first: &str, last: &str) -> Value {
    serde_json::to_value(nosse_core::Person::new(first, last)).unwrap()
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
    assert!(registered.len() > 100, "nie udało się odczytać listy poleceń ({})", registered.len());

    let js_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui").join("js");
    let call_rx = regex_lite_calls();
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(&js_dir).unwrap().flatten() {
        let text = std::fs::read_to_string(entry.path()).unwrap();
        for name in call_rx(&text) {
            if !registered.contains(&name) {
                missing.push(format!("{} -> {name}", entry.file_name().to_string_lossy()));
            }
        }
    }
    assert!(missing.is_empty(), "interfejs wywołuje polecenia, których nie ma w programie: {missing:?}");
}

/// Extracts names from `invoke("name"` / `call("name"` without depending on a regex library.
fn regex_lite_calls() -> impl Fn(&str) -> Vec<String> {
    |text: &str| {
        let mut out = Vec::new();
        for prefix in ["invoke(\"", "call(\""] {
            let mut rest = text;
            while let Some(i) = rest.find(prefix) {
                let tail = &rest[i + prefix.len()..];
                let name: String = tail.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                if !name.is_empty() {
                    out.push(name);
                }
                rest = tail;
            }
        }
        out
    }
}

#[test]
fn nieznane_polecenie_i_zle_argumenty_daja_blad() {
    let h = Harness::new();
    assert!(h.call("nie_ma_takiego", json!({})).is_err());
    // snake_case arguments instead of camelCase are NOT accepted — just like from the UI
    let tree = h.ok("create_tree", json!({ "name": "Rodzina" }));
    assert!(h.call("list_persons", json!({ "tree_id": tree["id"] })).is_err());
    assert!(h.call("list_persons", json!({ "treeId": tree["id"] })).is_ok());
}

#[test]
fn drzewo_osoby_rodzina_i_usuwanie() {
    let h = Harness::new();
    let tree = h.ok("create_tree", json!({ "name": "Rodzina Testowa" }));
    let tree_id = tree["id"].clone();
    assert_eq!(h.ok("list_trees", json!({})).as_array().unwrap().len(), 1);

    let mut ids = Vec::new();
    for (first, last) in [("Jan", "Nowak"), ("Anna", "Nowak"), ("Piotr", "Nowak")] {
        let saved = h.ok("save_person", json!({ "treeId": tree_id, "person": person_json(first, last), "isNew": true }));
        ids.push(saved["person"]["id"].clone());
    }
    let persons = h.ok("list_persons", json!({ "treeId": tree_id }));
    assert_eq!(persons.as_array().unwrap().len(), 3);
    // the person folder was created on disk
    assert!(h.data_dir().join("Rodzina Testowa").join("Nowak").join("Nowak_Jan").join("zdjecia").is_dir());

    // a marriage and a child (with the other parent)
    h.ok("link_relative", json!({ "personId": ids[0], "relativeId": ids[1], "relation": "wife", "otherParentId": null }));
    h.ok("link_relative", json!({ "personId": ids[0], "relativeId": ids[2], "relation": "son", "otherParentId": ids[1] }));
    let family = h.ok("get_family", json!({ "personId": ids[2] }));
    assert_eq!(family.as_array().unwrap().len(), 2, "syn ma dwoje rodziców: {family}");

    // removing a person from their only tree = a full removal
    assert_eq!(h.ok("remove_person", json!({ "treeId": tree_id, "personId": ids[2] })), json!(true));
    assert_eq!(h.ok("list_persons", json!({ "treeId": tree_id })).as_array().unwrap().len(), 2);
}

#[test]
fn import_gedcom_podglad_i_zapis() {
    let h = Harness::new();
    let ged = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("nosse-import").join("tests").join("fixtures").join("mini.ged");
    let path = ged.to_string_lossy().to_string();
    let preview = h.ok("import_preview", json!({ "path": path, "kind": "gedcom", "treeId": null }));
    let rows = preview["rows"].as_array().unwrap().len();
    assert!(rows >= 3, "podgląd: {preview}");
    let all: Vec<usize> = (0..rows).collect();
    let out = h.ok("import_commit", json!({ "path": path, "kind": "gedcom", "treeId": null, "newTreeName": "Z GEDCOM", "selected": all }));
    assert_eq!(out["added"].as_u64().unwrap() as usize, rows);
    let persons = h.ok("list_persons", json!({ "treeId": out["tree_id"] }));
    assert_eq!(persons.as_array().unwrap().len(), rows);
    // importing again into the same tree duplicates nothing
    let again = h.ok(
        "import_commit",
        json!({ "path": path, "kind": "gedcom", "treeId": out["tree_id"], "selected": (0..rows).collect::<Vec<_>>() }),
    );
    assert_eq!(again["added"], json!(0));
}

#[test]
fn pliki_osoby_kopie_i_eksport_drzewa() {
    let h = Harness::new();
    let tree = h.ok("create_tree", json!({ "name": "Pliki" }));
    let saved = h.ok("save_person", json!({ "treeId": tree["id"], "person": person_json("Ewa", "Nowak"), "isNew": true }));
    let pid = saved["person"]["id"].clone();

    let src = h.dir.path().join("akt.jpg");
    std::fs::write(&src, b"JPEG-TEST").unwrap();
    let media = h.ok(
        "add_media",
        json!({ "treeId": tree["id"], "personId": pid, "srcPath": src.to_string_lossy(), "kind": "Document", "description": "akt", "date": "1900", "certificateType": "None" }),
    );
    assert!(media["file_path"].as_str().unwrap().ends_with("/dokumenty/akt.jpg"), "{media}");
    assert!(h.data_dir().join(media["file_path"].as_str().unwrap()).is_file());
    assert_eq!(h.ok("list_media", json!({ "personId": pid })).as_array().unwrap().len(), 1);
    // the same file a second time — refused
    assert!(h.call("add_media", json!({ "treeId": tree["id"], "personId": pid, "srcPath": src.to_string_lossy(), "kind": "Document", "description": "", "date": "", "certificateType": "None" })).is_err());

    // a manual database backup with a suffix
    let backup = h.ok("backup_now", json!({ "suffix": "test_ipc" }));
    assert_eq!(backup["manual"], json!(true));

    // a tree backup to ZIP and restoring it as a new tree
    let zip = h.dir.path().join("kopia.zip");
    let info = h.ok("export_tree_zip", json!({ "treeId": tree["id"], "path": zip.to_string_lossy() }));
    assert_eq!(info["persons"], json!(1));
    assert_eq!(h.ok("tree_zip_name", json!({ "path": zip.to_string_lossy() })), json!("Pliki"));
    let restored = h.ok("import_tree_zip", json!({ "path": zip.to_string_lossy() }));
    assert_eq!(restored["tree_name"], json!("Pliki (z kopii)"));
    assert_eq!(restored["persons"], json!(1));
}

#[test]
fn ustawienia_serwisy_i_polozenie_danych() {
    let h = Harness::new();
    let services = h.ok("get_services", json!({}));
    assert!(services.as_array().unwrap().len() > 5);
    h.ok("save_services", json!({ "list": services }));
    let loc = h.ok("get_location", json!({}));
    assert_eq!(loc["data_dir"], json!(h.data_dir().display().to_string()));
    assert!(h.ok("check_integrity", json!({})).as_array().unwrap().is_empty(), "baza powinna być spójna");
    // the default tree: write and read
    let tree = h.ok("create_tree", json!({ "name": "Domyślne" }));
    h.ok("set_default_tree", json!({ "treeId": tree["id"] }));
    assert_eq!(h.ok("get_default_tree", json!({})), tree["id"]);
}

#[test]
fn baza_i_pliki_w_osobnych_folderach() {
    let h = Harness::new();
    let loc = h.ok("get_location", json!({}));
    assert_eq!(loc["db_dir"], loc["data_dir"], "domyślnie baza leży razem z plikami");

    // a relative path is refused; with a full path both folders are created and the pointer written
    assert!(h.call("set_location", json!({ "path": "Dane", "copyData": false })).is_err());
    let (files, db) = (h.dir.path().join("pliki"), h.dir.path().join("baza"));
    h.ok("set_location", json!({ "path": files.to_string_lossy(), "copyData": false, "dbPath": db.to_string_lossy() }));
    assert!(files.is_dir() && db.is_dir());
    let pointer = std::fs::read_to_string(h.dir.path().join("app").join("location.json")).unwrap();
    let v: Value = serde_json::from_str(&pointer).unwrap();
    assert_eq!(v["data_dir"], json!(files.display().to_string()));
    assert_eq!(v["db_dir"], json!(db.display().to_string()));

    // copying data: the database lands in the database folder, the person folders in the files folder
    let tree = h.ok("create_tree", json!({ "name": "Kopiowanie" }));
    h.ok("save_person", json!({ "treeId": tree["id"], "person": person_json("Jan", "Nowak"), "isNew": true }));
    let (files2, db2) = (h.dir.path().join("pliki2"), h.dir.path().join("baza2"));
    let done = h.ok("set_location", json!({ "path": files2.to_string_lossy(), "copyData": true, "dbPath": db2.to_string_lossy() }));
    assert!(done["files"].as_u64().unwrap() >= 1);
    assert!(db2.join("genea.sqlite").is_file());
    assert!(!files2.join("genea.sqlite").exists());
    assert!(files2.join("Kopiowanie").join("Nowak").join("Nowak_Jan").is_dir());

    // back to the defaults removes the pointer
    h.ok("set_location", json!({ "path": "", "copyData": false }));
    assert!(!h.dir.path().join("app").join("location.json").exists());
}

#[test]
fn drzewo_w_wybranym_folderze() {
    let h = Harness::new();
    // an existing folder (e.g. copied from version 1) with a surname folder inside is offered and can be reused
    std::fs::create_dir_all(h.data_dir().join("Stare_Drzewo").join("Nowak")).unwrap();
    std::fs::create_dir_all(h.data_dir().join("kopie")).unwrap();
    let folders = h.ok("data_folders", json!({}));
    let names: Vec<&str> = folders.as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"Stare_Drzewo") && !names.contains(&"kopie"), "{folders}");

    let tree = h.ok("create_tree", json!({ "name": "Rodzina", "folder": "Stare_Drzewo" }));
    assert_eq!(tree["folder"], json!("Stare_Drzewo"));
    // the folder is now taken; a second tree cannot share it, and a path is not a folder name
    assert!(h.call("create_tree", json!({ "name": "Inne", "folder": "stare_drzewo" })).is_err());
    assert!(h.call("create_tree", json!({ "name": "Inne", "folder": "a/b" })).is_err());
    let used = h.ok("data_folders", json!({}));
    assert_eq!(used.as_array().unwrap().iter().find(|f| f["name"] == "Stare_Drzewo").unwrap()["used_by"], json!("Rodzina"));

    // a person lands under the chosen folder
    let saved = h.ok("save_person", json!({ "treeId": tree["id"], "person": person_json("Jan", "Nowak"), "isNew": true }));
    assert!(saved["person"]["id"].is_string());
    assert!(h.data_dir().join("Stare_Drzewo").join("Nowak").join("Nowak_Jan").join("zdjecia").is_dir());

    // a GEDCOM import into a new tree can name the folder as well
    let ged = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("nosse-import").join("tests").join("fixtures").join("mini.ged");
    let path = ged.to_string_lossy().to_string();
    let out = h.ok(
        "import_commit",
        json!({ "path": path, "kind": "gedcom", "treeId": null, "newTreeName": "Z GEDCOM", "newTreeFolder": "Import_GED", "selected": [0, 1, 2] }),
    );
    let trees = h.ok("list_trees", json!({}));
    let imported = trees.as_array().unwrap().iter().find(|t| t["id"] == out["tree_id"]).unwrap();
    assert_eq!(imported["folder"], json!("Import_GED"));
}

fn save(h: &Harness, tree: &Value, person: Value, is_new: bool) -> Value {
    h.ok("save_person", json!({ "treeId": tree["id"], "person": person, "isNew": is_new }))
}

fn jan(year: &str) -> Value {
    let mut p = person_json("Jan", "Nowak");
    p["birth_date"] = json!(year);
    p
}

fn add_document(h: &Harness, tree: &Value, person: &Value, content: &str) -> String {
    let src = h.dir.path().join("akt.jpg");
    std::fs::write(&src, content).unwrap();
    let m = h.ok(
        "add_media",
        json!({ "treeId": tree["id"], "personId": person["id"], "srcPath": src.to_string_lossy(), "kind": "Document", "description": "", "date": "", "certificateType": "None" }),
    );
    m["file_path"].as_str().unwrap().to_string()
}

fn first_file(h: &Harness, person: &Value) -> String {
    h.ok("list_media", json!({ "personId": person["id"] }))[0]["file_path"].as_str().unwrap().to_string()
}

#[test]
fn osoby_o_tych_samych_danych_maja_osobne_foldery() {
    let h = Harness::new();
    let tree = h.ok("create_tree", json!({ "name": "T" }));
    let a = save(&h, &tree, jan("1900"), true)["person"].clone();
    let b = save(&h, &tree, jan("1900"), true)["person"].clone();
    let file_a = add_document(&h, &tree, &a, "A");
    let file_b = add_document(&h, &tree, &b, "B");
    assert_eq!(file_a, "T/Nowak/Nowak_Jan_1900/dokumenty/akt.jpg");
    assert_eq!(file_b, "T/Nowak/Nowak_Jan_1900_2/dokumenty/akt.jpg");
    // the number is not a stale name
    let issues = h.ok("file_check", json!({ "treeId": tree["id"] }));
    assert!(issues.as_array().unwrap().is_empty(), "{issues}");

    // changing A moves only A's folder; saving B without a change keeps its number
    let mut a2 = a.clone();
    a2["birth_date"] = json!("1901");
    assert_eq!(save(&h, &tree, a2, false)["warnings"], json!([]));
    assert_eq!(save(&h, &tree, b.clone(), false)["warnings"], json!([]));
    assert_eq!(first_file(&h, &a), "T/Nowak/Nowak_Jan_1901/dokumenty/akt.jpg");
    assert_eq!(first_file(&h, &b), file_b);
    assert_eq!(std::fs::read(h.data_dir().join(first_file(&h, &a))).unwrap(), b"A");
    assert_eq!(std::fs::read(h.data_dir().join(&file_b)).unwrap(), b"B");

    // B becomes A's namesake again: the taken name is not touched
    let mut b2 = b.clone();
    b2["birth_date"] = json!("1901");
    save(&h, &tree, b2, false);
    assert_eq!(first_file(&h, &b), "T/Nowak/Nowak_Jan_1901_2/dokumenty/akt.jpg");
    assert!(h.data_dir().join(first_file(&h, &b)).is_file() && h.data_dir().join(first_file(&h, &a)).is_file());
}

/// Databases from earlier versions have folders shared by two people: such a folder is never moved.
#[test]
fn wspolny_folder_z_dawnej_bazy_zostaje_na_miejscu() {
    use tauri::Manager;
    let h = Harness::new();
    let tree = h.ok("create_tree", json!({ "name": "T" }));
    let a = save(&h, &tree, jan("1900"), true)["person"].clone();
    let b = save(&h, &tree, jan("1900"), true)["person"].clone();
    let id = |v: &Value| v["id"].as_str().unwrap().parse::<uuid::Uuid>().unwrap();
    h._app.state::<AppState>().db.lock().unwrap().set_folder_path(id(&tree), id(&b), "T/Nowak/Nowak_Jan_1900").unwrap();
    let file_b = add_document(&h, &tree, &b, "B");
    let mut a2 = a.clone();
    a2["birth_date"] = json!("1901");
    let r = save(&h, &tree, a2, false);
    assert_eq!(r["warnings"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(first_file(&h, &b), file_b);
    assert!(h.data_dir().join(file_b).is_file());
}

#[test]
fn zmiana_nazwiska_zabiera_pliki_zrodla_i_wpisy_innych_osob() {
    use tauri::Manager;
    let h = Harness::new();
    let tree = h.ok("create_tree", json!({ "name": "T" }));
    let p = save(&h, &tree, person_json("Ewa", "Lis"), true)["person"].clone();
    let other = save(&h, &tree, person_json("Adam", "Lis"), true)["person"].clone();
    let file = add_document(&h, &tree, &p, "C");
    // another person's record pointing into Ewa's folder
    {
        let st = h._app.state::<AppState>();
        let db = st.db.lock().unwrap();
        let mut m = db.list_media_files().unwrap().remove(0);
        m.id = uuid::Uuid::now_v7();
        m.person_id = other["id"].as_str().unwrap().parse().unwrap();
        db.add_media_file(&m).unwrap();
    }
    let sid = uuid::Uuid::now_v7().to_string();
    h.ok("save_source", json!({ "source": { "id": sid, "name": "Akt", "file_path": file, "person_id": p["id"] } }));
    let mut p2 = p.clone();
    p2["last_name"] = json!("Wilk");
    assert_eq!(save(&h, &tree, p2, false)["warnings"], json!([]));
    let expected = "T/Wilk/Wilk_Ewa/dokumenty/akt.jpg";
    assert!(h.data_dir().join(expected).is_file());
    assert_eq!(first_file(&h, &p), expected);
    assert_eq!(first_file(&h, &other), expected);
    let sources = h.ok("list_sources", json!({})).to_string();
    assert!(sources.contains(expected) && !sources.contains(&file), "{sources}");
}

/// The interface must not run foreign scripts nor write text files under a path of its choice.
#[test]
fn zabezpieczenia_interfejsu() {
    for conf in [include_str!("../tauri.conf.json"), include_str!("../../nosse-photo-app/tauri.conf.json")] {
        let v: Value = serde_json::from_str(conf).unwrap();
        let csp = v["app"]["security"]["csp"].as_str().expect("CSP jest ustawione");
        assert!(csp.contains("script-src 'self';") && csp.contains("default-src 'self';"), "{csp}");
    }
    let h = Harness::new();
    let target = h.dir.path().join("x.bat");
    assert!(h.call("save_text_file", json!({ "path": target.to_string_lossy(), "text": "x" })).is_err());
    let args = json!({ "title": "", "fileName": "x.bat", "filterName": "", "extension": "bat", "text": "x" });
    assert!(h.call("save_text_file", args).is_err());
    assert!(!target.exists());
}

#[test]
fn brak_bazy_nie_tworzy_po_cichu_pustej() {
    let h = Harness::with(|s| s.missing_db = Some(s.db_dir.join("zniknela").join("genea.sqlite")));
    let app = h.dir.path().join("app");
    let (old, new, empty) = (h.dir.path().join("stare"), h.dir.path().join("nowe"), h.dir.path().join("puste"));
    std::fs::create_dir_all(&new).unwrap();
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(new.join("genea.sqlite"), b"x").unwrap();
    nosse_db::pointer::write(&app, &nosse_db::pointer::Pointer { data_dir: Some(old), db_dir: None }).unwrap();
    nosse_db::pointer::mark_database(&app);
    assert!(h.ok("startup_problem", json!({})).as_str().unwrap().contains("zniknela"));
    let set =
        |dir: &std::path::Path, create: bool| h.call("use_database_folder", json!({ "path": dir.to_string_lossy(), "create": create }));
    assert_eq!(set(&empty, false).unwrap_err()["code"], "loc.noDbThere");
    assert_eq!(set(&new, true).unwrap_err()["code"], "loc.dbExists");
    // the files moved together with the database
    set(&new, false).unwrap();
    assert_eq!(nosse_db::pointer::dirs(&app), (new.clone(), new.clone()));
    assert_eq!(nosse_db::pointer::missing_database(&app), None);
    // a new empty database only in the folder that the user pointed at
    set(&empty, true).unwrap();
    assert_eq!(nosse_db::pointer::dirs(&app), (new, empty));
    assert_eq!(nosse_db::pointer::missing_database(&app), None);
    // normally the command is refused
    assert_eq!(Harness::new().ok("startup_problem", json!({})), Value::Null);
    assert!(Harness::new().call("use_database_folder", json!({ "path": "C:/x", "create": true })).is_err());
}
