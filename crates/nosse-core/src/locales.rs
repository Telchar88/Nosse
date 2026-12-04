// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The translations of the user interface. The source of truth is `locales/<app>/<code>.json` in the repository root;
//! `build.rs` embeds every file found there. English (`en`) is the base language: it defines the set of keys.

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

/// All languages of one application as a single JSON object `{"<code>": {…}, …}` (the files are already valid JSON).
pub fn bundle(files: &[(&str, &str)]) -> String {
    let parts: Vec<String> = files.iter().map(|(code, text)| format!("{code:?}:{text}")).collect();
    format!("{{{}}}", parts.join(","))
}
