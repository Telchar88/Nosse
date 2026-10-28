// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The queue for bulk processing: a photo is set aside TOGETHER WITH ITS OWN
//! settings (sliders, rotation, straightening, crop, people, description) and processed together at the end. An entry is remembered settings,
//! not a closed matter: going back to the photo restores them, and corrections update the entry (the key is the file path, case-
//! insensitive). Brush strokes are NOT saved — a photo with a brush is processed singly (the user's decision).
//! Only photos processed without error leave the queue.

use std::path::{Path, PathBuf};

use genea_photo_core::exif::PhotoMeta;
use genea_photo_core::settings::RetouchSettings;
use serde::{Deserialize, Serialize};

use crate::RectDto;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PersonRef {
    pub id: String,
    pub tag: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct QueueItem {
    pub source_file: String,
    pub settings: RetouchSettings,
    pub rotation: i32,
    pub angle: f64,
    pub crop: Option<RectDto>,
    pub people: Vec<PersonRef>,
    pub meta: Option<PhotoMeta>,
    /// copy the result to people's folders (tree `tree_id`)
    pub copy_to_tree: bool,
    pub tree_id: Option<String>,
    /// "jpg" | "source"
    pub copy_what: String,
    /// "Photo" | "Document"
    pub kind: String,
    pub added_at: String,
    pub updated_at: String,
}

impl Default for QueueItem {
    fn default() -> Self {
        QueueItem {
            source_file: String::new(),
            settings: RetouchSettings::default(),
            rotation: 0,
            angle: 0.0,
            crop: None,
            people: Vec::new(),
            meta: None,
            copy_to_tree: false,
            tree_id: None,
            copy_what: "jpg".into(),
            kind: "Photo".into(),
            added_at: String::new(),
            updated_at: String::new(),
        }
    }
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

pub struct QueueStore {
    pub file: PathBuf,
}

impl QueueStore {
    pub fn load(&self) -> Vec<QueueItem> {
        std::fs::read_to_string(&self.file).ok().and_then(|t| serde_json::from_str::<Vec<QueueItem>>(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, items: &[QueueItem]) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(items).map_err(|e| e.to_string())?;
        genea_photo_core::imageio::write_atomic(&self.file, &bytes).map_err(|e| e.to_string())
    }

    /// Entries pointing at nonexistent files are dropped (e.g. a deleted source directory).
    pub fn load_existing(&self) -> Vec<QueueItem> {
        let all = self.load();
        let kept: Vec<QueueItem> = all.iter().filter(|i| Path::new(&i.source_file).is_file()).cloned().collect();
        if kept.len() != all.len() {
            let _ = self.save(&kept);
        }
        kept
    }

    /// Adds or updates an entry (key = path); keeps the date added.
    pub fn upsert(&self, mut item: QueueItem, now: &str) -> Result<(), String> {
        let mut items = self.load();
        match items.iter_mut().find(|i| same(&i.source_file, &item.source_file)) {
            Some(old) => {
                item.added_at = old.added_at.clone();
                item.updated_at = now.into();
                *old = item;
            }
            None => {
                item.added_at = now.into();
                item.updated_at = now.into();
                items.push(item);
            }
        }
        self.save(&items)
    }

    pub fn remove(&self, paths: &[String]) -> Result<usize, String> {
        let mut items = self.load();
        let before = items.len();
        items.retain(|i| !paths.iter().any(|p| same(p, &i.source_file)));
        self.save(&items)?;
        Ok(before - items.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_aktualizuje_wpis_zamiast_dublowac_i_zachowuje_date_dodania() {
        let dir = tempfile::tempdir().unwrap();
        let store = QueueStore { file: dir.path().join("kolejka.json") };
        let a = dir.path().join("A.jpg");
        std::fs::write(&a, b"x").unwrap();
        let item = |name: &str| QueueItem {
            source_file: a.to_string_lossy().to_string(),
            settings: RetouchSettings { name: name.into(), denoise: 30, ..Default::default() },
            ..Default::default()
        };
        store.upsert(item("pierwszy"), "2026-10-25T10:00:00Z").unwrap();
        let mut again = item("drugi");
        again.source_file = again.source_file.to_uppercase(); // letter case in the path does not matter
        store.upsert(again, "2026-10-25T11:00:00Z").unwrap();
        let all = store.load();
        assert_eq!(all.len(), 1);
        assert_eq!(
            (all[0].settings.name.as_str(), all[0].added_at.as_str(), all[0].updated_at.as_str()),
            ("drugi", "2026-10-25T10:00:00Z", "2026-10-25T11:00:00Z")
        );
        // entries without a file disappear on load
        std::fs::remove_file(&a).unwrap();
        assert!(store.load_existing().is_empty());
        assert_eq!(store.remove(&["nic".into()]).unwrap(), 0);
    }
}
