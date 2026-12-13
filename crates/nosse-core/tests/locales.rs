// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Guards the translation files in `locales/<app>/<code>.json`:
//! - English (`en`) is the base language: it defines the set of keys;
//! - languages listed in `COMPLETE` must have exactly the same keys, every other language may lack some (they fall back to English)
//!   but must not have keys that English does not have;
//! - placeholders (`{n}`) and array lengths must agree with English, otherwise the program would show a broken text;
//! - every key the interface scripts use literally must exist in English.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const COMPLETE: [&str; 3] = ["en", "pl", "de"];
const APPS: [(&str, &[(&str, &str)]); 2] =
    [("nosse-app", nosse_core::locales::NOSSE_APP), ("nosse-photo-app", nosse_core::locales::NOSSE_PHOTO_APP)];

fn load(files: &[(&str, &str)]) -> BTreeMap<String, BTreeMap<String, Value>> {
    files
        .iter()
        .map(|(code, text)| {
            let v: Value = serde_json::from_str(text).unwrap_or_else(|e| panic!("{code}.json is not valid JSON: {e}"));
            let obj = v.as_object().unwrap_or_else(|| panic!("{code}.json is not an object"));
            (code.to_string(), obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        })
        .collect()
}

fn placeholders(text: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        match rest[i..].find('}') {
            Some(j) => {
                let name = &rest[i + 1..i + j];
                if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    set.insert(name.to_string());
                }
                rest = &rest[i + j + 1..];
            }
            None => break,
        }
    }
    set
}

fn strings(v: &Value) -> Vec<&str> {
    match v {
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().flat_map(strings).collect(),
        _ => panic!("a translation must be a string or an array of strings: {v}"),
    }
}

#[test]
fn pliki_tlumaczen_sa_spojne_z_angielskim() {
    let mut problems = Vec::new();
    for (app, files) in APPS {
        let all = load(files);
        let en = all.get("en").unwrap_or_else(|| panic!("{app}: the base language file en.json is missing"));
        for code in COMPLETE {
            assert!(all.contains_key(code), "{app}: {code}.json is missing");
        }
        for (code, dict) in &all {
            if !matches!(dict.get("_name"), Some(Value::String(s)) if !s.is_empty()) {
                problems.push(format!("{app}/{code}: the entry \"_name\" (the language's own name) is missing"));
            }
            for key in dict.keys().filter(|k| !en.contains_key(*k)) {
                problems.push(format!("{app}/{code}: key \"{key}\" does not exist in en.json"));
            }
            let missing: Vec<&String> = en.keys().filter(|k| !dict.contains_key(*k)).collect();
            if COMPLETE.contains(&code.as_str()) {
                for key in missing {
                    problems.push(format!("{app}/{code}: key \"{key}\" is missing"));
                }
            } else if !missing.is_empty() {
                println!("{app}/{code}: {} of {} keys untranslated (English is used for them)", missing.len(), en.len());
            }
            for (key, value) in dict.iter().filter(|(k, _)| en.contains_key(*k)) {
                let base = &en[key];
                if value.is_array() != base.is_array()
                    || (value.is_array() && value.as_array().map(Vec::len) != base.as_array().map(Vec::len))
                {
                    problems.push(format!("{app}/{code}: \"{key}\" has a different shape than in en.json (string/array, length)"));
                    continue;
                }
                let (a, b): (BTreeSet<String>, BTreeSet<String>) = (
                    strings(base).iter().flat_map(|s| placeholders(s)).collect(),
                    strings(value).iter().flat_map(|s| placeholders(s)).collect(),
                );
                if a != b {
                    problems.push(format!("{app}/{code}: \"{key}\" uses placeholders {b:?}, en.json has {a:?}"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "translation problems:\n{}", problems.join("\n"));
}

fn ui_files(app: &str) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                if e.file_name() != "vendor" {
                    walk(&p, out);
                }
            } else if matches!(p.extension().and_then(|x| x.to_str()), Some("js" | "html")) {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(app).join("ui"), &mut out);
    out
}

/// Keys written literally: `t("key"` / `tv("key"` / `tn("key"` (then `key_other` must exist) and the `data-i18n*="key"` attributes.
fn used_keys(text: &str) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    for (call, plural) in [("t(\"", false), ("tv(\"", false), ("tn(\"", true)] {
        for (i, _) in text.match_indices(call) {
            if text[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '$') {
                continue;
            }
            let rest = &text[i + call.len()..];
            let Some(end) = rest.find('"') else { continue };
            let (key, after) = (&rest[..end], rest[end + 1..].chars().next());
            if !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') && matches!(after, Some(',' | ')')) {
                found.push((key.to_string(), plural));
            }
        }
    }
    for attr in ["data-i18n=\"", "data-i18n-ph=\"", "data-i18n-title=\""] {
        for (i, _) in text.match_indices(attr) {
            let rest = &text[i + attr.len()..];
            if let Some(end) = rest.find('"') {
                found.push((rest[..end].to_string(), false));
            }
        }
    }
    found
}

#[test]
fn uzywane_klucze_istnieja_w_angielskim() {
    let mut problems = Vec::new();
    for (app, files) in APPS {
        let en = load(files).remove("en").unwrap();
        let mut seen = 0;
        for f in ui_files(app) {
            // comment lines may show example calls such as t("key")
            let text: Vec<String> =
                std::fs::read_to_string(&f).unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).map(String::from).collect();
            let text = text.join("\n");
            for (key, plural) in used_keys(&text) {
                seen += 1;
                let wanted = if plural { format!("{key}_other") } else { key.clone() };
                if !en.contains_key(&wanted) {
                    problems
                        .push(format!("{}: key \"{wanted}\" is not in locales/{app}/en.json", f.file_name().unwrap().to_string_lossy()));
                }
            }
        }
        assert!(seen > 50, "{app}: too few keys found in the interface ({seen}); did the pattern break?");
    }
    assert!(problems.is_empty(), "keys used by the interface but missing from the base language:\n{}", problems.join("\n"));
}

/// Every error code the backend raises (`AppError::code("…")`) needs its translation `err.<code>` in the base language.
#[test]
fn kody_bledow_maja_tlumaczenia() {
    let mut problems = Vec::new();
    for (app, files) in APPS {
        let en = load(files).remove("en").unwrap();
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(app).join("src");
        let mut seen = 0;
        for e in std::fs::read_dir(&src).unwrap().flatten() {
            if e.path().extension().is_none_or(|x| x != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(e.path()).unwrap();
            for (i, _) in text.match_indices("AppError::code(\"") {
                let rest = &text[i + "AppError::code(\"".len()..];
                let code = &rest[..rest.find('"').unwrap()];
                seen += 1;
                if !en.contains_key(&format!("err.{code}")) {
                    problems.push(format!("{app}: error code \"{code}\" has no key err.{code} in en.json"));
                }
            }
        }
        assert!(seen > 5, "{app}: too few error codes found ({seen})");
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
