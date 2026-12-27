// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The queue for bulk processing: a photo is set aside TOGETHER WITH ITS OWN
//! settings (sliders, rotation, straightening, crop, people, description) and processed together at the end. An entry is remembered settings,
//! not a closed matter: going back to the photo restores them, and corrections update the entry (the key is the file path; its
//! letter case matters only where the system tells such files apart). Brush strokes are NOT saved — a photo with a brush is processed singly (the user's decision).
//! Only photos processed without error leave the queue.

use std::path::{Path, PathBuf};

use nosse_core::files::path_key;
use nosse_photo_core::exif::PhotoMeta;
use nosse_photo_core::settings::RetouchSettings;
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
    /// the people come from what was remembered, nobody was chosen by hand: the file's own tags stay
    pub keep_tags: bool,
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
    /// The photo cannot be reached right now (a disconnected drive?). Worked out for the list, never read from the file.
    #[serde(skip_deserializing)]
    pub missing: bool,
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
            keep_tags: false,
            meta: None,
            copy_to_tree: false,
            tree_id: None,
            copy_what: "jpg".into(),
            kind: "Photo".into(),
            added_at: String::new(),
            updated_at: String::new(),
            missing: false,
        }
    }
}

fn same(a: &str, b: &str) -> bool {
    path_key(a) == path_key(b)
}

pub struct QueueStore {
    pub file: PathBuf,
}

impl QueueStore {
    pub fn load(&self) -> Vec<QueueItem> {
        self.read().unwrap_or_default()
    }

    /// The entries before a change. A file that cannot be read is an error (otherwise the change would overwrite the whole
    /// queue); a damaged one is set aside under another name.
    fn read(&self) -> Result<Vec<QueueItem>, String> {
        let bytes = match std::fs::read(&self.file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("{}: {e}", self.file.display())),
        };
        if let Ok(items) = serde_json::from_slice(&bytes) {
            return Ok(items);
        }
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
        std::fs::rename(&self.file, self.file.with_extension(format!("uszkodzona_{secs}.json"))).map_err(|e| e.to_string())?;
        Ok(Vec::new())
    }

    pub fn save(&self, items: &[QueueItem]) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(items).map_err(|e| e.to_string())?;
        nosse_photo_core::imageio::write_atomic(&self.file, &bytes).map_err(|e| e.to_string())
    }

    /// The entries for the list. One whose photo cannot be reached is only marked: the drive may come back, and the settings
    /// exist nowhere else. Only the user removes entries (or a successful processing).
    pub fn load_checked(&self) -> Vec<QueueItem> {
        let mut all = self.load();
        for i in &mut all {
            i.missing = !Path::new(&i.source_file).is_file();
        }
        all
    }

    /// Adds or updates an entry (key = path); keeps the date added.
    pub fn upsert(&self, mut item: QueueItem, now: &str) -> Result<(), String> {
        let mut items = self.read()?;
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
        let mut items = self.read()?;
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
        if cfg!(windows) {
            again.source_file = again.source_file.to_uppercase(); // letter case in the path does not matter there
        }
        store.upsert(again, "2026-10-25T11:00:00Z").unwrap();
        let all = store.load();
        assert_eq!(all.len(), 1);
        assert_eq!(
            (all[0].settings.name.as_str(), all[0].added_at.as_str(), all[0].updated_at.as_str()),
            ("drugi", "2026-10-25T10:00:00Z", "2026-10-25T11:00:00Z")
        );
        // an entry whose file is out of reach stays, with its settings, and is only marked
        std::fs::remove_file(&a).unwrap();
        let listed = store.load_checked();
        assert_eq!((listed.len(), listed[0].missing, listed[0].settings.denoise), (1, true, 30));
        assert_eq!(store.remove(&["nic".into()]).unwrap(), 0);
        std::fs::write(&a, b"x").unwrap();
        assert!(!store.load_checked()[0].missing);
    }

    /// On Linux `A.jpg` and `a.jpg` are two photos: each keeps its own settings.
    #[cfg(target_os = "linux")]
    #[test]
    fn zdjecia_rozne_tylko_wielkoscia_liter_maja_osobne_wpisy() {
        let dir = tempfile::tempdir().unwrap();
        let store = QueueStore { file: dir.path().join("kolejka.json") };
        for (path, denoise) in [("/zdjecia/A.jpg", 10), ("/zdjecia/a.jpg", 20)] {
            let settings = RetouchSettings { denoise, ..Default::default() };
            store.upsert(QueueItem { source_file: path.into(), settings, ..Default::default() }, "1").unwrap();
        }
        assert_eq!(store.load().iter().map(|i| i.settings.denoise).collect::<Vec<_>>(), vec![10, 20]);
        assert_eq!(store.remove(&["/zdjecia/a.jpg".into()]).unwrap(), 1);
        assert_eq!(store.load()[0].source_file, "/zdjecia/A.jpg");
    }

    #[test]
    fn uszkodzona_kolejka_jest_odkladana_a_nie_nadpisywana() {
        let dir = tempfile::tempdir().unwrap();
        let store = QueueStore { file: dir.path().join("kolejka.json") };
        std::fs::write(&store.file, b"[{\"source_file\": \"a.jpg\"").unwrap();
        store.upsert(QueueItem { source_file: "b.jpg".into(), ..Default::default() }, "1").unwrap();
        assert_eq!(store.load().len(), 1);
        let aside =
            std::fs::read_dir(dir.path()).unwrap().flatten().find(|e| e.file_name().to_string_lossy().contains("uszkodzona")).unwrap();
        assert!(std::fs::read_to_string(aside.path()).unwrap().contains("a.jpg"));
        // a queue that cannot be read at all is not replaced with a new one
        let blocked = QueueStore { file: dir.path().join("katalog") };
        std::fs::create_dir(&blocked.file).unwrap();
        assert!(blocked.upsert(QueueItem::default(), "1").is_err());
    }
}
