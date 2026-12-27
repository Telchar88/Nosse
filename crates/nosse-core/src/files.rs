// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Copying a person's files into their folders (one per tree).

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::folders::{sanitize, to_db_path};

/// File kind -> the person's subfolder.
pub fn subfolder_for(kind: &str) -> &'static str {
    match kind {
        "Photo" => "zdjecia",
        "Document" => "dokumenty",
        _ => "inne",
    }
}

/// Guesses the file kind from its extension (Photo / Document / Other).
pub fn guess_kind(file_name: &str) -> &'static str {
    let ext = file_name.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "heic" => "Photo",
        "pdf" | "doc" | "docx" | "odt" | "txt" | "rtf" => "Document",
        _ => "Other",
    }
}

/// The key under which a path on THIS computer is compared: Windows and macOS ignore letter case, on Linux `A.jpg` and `a.jpg`
/// are two files.
pub fn path_key(path: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        path.replace('/', "\\").to_lowercase()
    } else {
        path.to_string()
    }
}

/// Paths registered in the database, asked about files found on the disk.
#[derive(Default)]
pub struct KnownPaths(std::collections::HashMap<String, Vec<String>>);

impl KnownPaths {
    pub fn insert(&mut self, rel: &str) {
        self.0.entry(rel.to_lowercase()).or_default().push(rel.to_string());
    }

    /// Whether the file `rel` is registered. A spelling that differs only in letter case is a different file only when the disk
    /// really holds both; otherwise it is the same one (Windows, or data brought from Windows).
    pub fn contains(&self, data_dir: &Path, rel: &str) -> bool {
        let Some(spellings) = self.0.get(&rel.to_lowercase()) else { return false };
        if spellings.iter().any(|s| s == rel) {
            return true;
        }
        let this = data_dir.join(rel).canonicalize().ok();
        spellings.iter().any(|s| match data_dir.join(s).canonicalize() {
            Ok(other) => this.as_ref() == Some(&other),
            Err(_) => true,
        })
    }
}

impl<S: AsRef<str>> FromIterator<S> for KnownPaths {
    fn from_iter<I: IntoIterator<Item = S>>(paths: I) -> Self {
        let mut known = Self::default();
        paths.into_iter().for_each(|p| known.insert(p.as_ref()));
        known
    }
}

/// A database path (relative, with `/`) turned into a full one — ONLY when it is purely relative (plain components only, no `..`,
/// drive letter, leading slash or `\`). Paths in the database may come from someone else's package, and "open file" runs a program.
pub fn safe_join(data_dir: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    // `:` is checked by hand because outside Windows `C:/x` parses as plain components; the app never writes it
    // (`safe_file_name` replaces it), so a path containing it comes from elsewhere - a drive letter or an NTFS stream.
    let ok = !rel.trim().is_empty()
        && !rel.contains('\\')
        && !rel.contains(':')
        && p.components().all(|c| matches!(c, std::path::Component::Normal(_)));
    ok.then(|| data_dir.join(p))
}
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// A file name safe on Linux and Windows; the extension is left untouched.
pub fn safe_file_name(name: &str) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let stem = sanitize(stem);
    let stem = if stem.is_empty() { "plik".to_string() } else { stem };
    let ext: String = ext.chars().filter(|c| c.is_alphanumeric() || *c == '.').take(12).collect();
    let ext = if ext.len() <= 1 { String::new() } else { ext };
    format!("{stem}{ext}")
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlacedFile {
    /// A path (relative, with `/`) inside the folder given as the root.
    pub primary_path: String,
    pub sha256: String,
    pub size: u64,
    /// How many copies were physically created (skipping those where a file with this content already lies).
    pub copied: usize,
}

/// Puts a file into a subfolder in ALL of the person's folders (`person_folders`, paths relative
/// to `data_dir`). When a file with the same content already lies in a given subfolder, it is not copied
/// again; name collisions are resolved by numbering "name (2).jpg".
pub fn place_file(data_dir: &Path, person_folders: &[String], primary: usize, subfolder: &str, src: &Path) -> io::Result<PlacedFile> {
    place_file_with(data_dir, person_folders, primary, subfolder, src, false)
}

/// Whether any of the folders already has a file with the SAME name but DIFFERENT content (e.g. a retouch saved again).
pub fn name_conflict(data_dir: &Path, person_folders: &[String], subfolder: &str, src: &Path) -> io::Result<bool> {
    let name = safe_file_name(&src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let sha = sha256_file(src)?;
    for folder in person_folders {
        let p = data_dir.join(folder).join(subfolder).join(&name);
        if p.is_file() && sha256_file(&p)? != sha {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `overwrite`: a file with the same name and different content is OVERWRITTEN (instead of appending "(2)").
pub fn place_file_with(
    data_dir: &Path,
    person_folders: &[String],
    primary: usize,
    subfolder: &str,
    src: &Path,
    overwrite: bool,
) -> io::Result<PlacedFile> {
    let sha = sha256_file(src)?;
    let size = fs::metadata(src)?.len();
    let name = safe_file_name(&src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let mut primary_path = String::new();
    let mut copied = 0;
    for (i, folder) in person_folders.iter().enumerate() {
        let dir = data_dir.join(folder).join(subfolder);
        fs::create_dir_all(&dir)?;
        let rel_of = |file: &str| to_db_path(&Path::new(folder).join(subfolder).join(file));
        let mut existing = None;
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let p = entry.path();
            if p.is_file() && entry.metadata()?.len() == size && sha256_file(&p)? == sha {
                existing = Some(entry.file_name().to_string_lossy().into_owned());
                break;
            }
        }
        let placed_name = match existing {
            Some(n) => n,
            None => {
                let target = if overwrite && dir.join(&name).is_file() { name.clone() } else { unique_name(&dir, &name) };
                fs::copy(src, dir.join(&target))?;
                copied += 1;
                target
            }
        };
        if i == primary {
            primary_path = rel_of(&placed_name);
        }
    }
    Ok(PlacedFile { primary_path, sha256: sha, size, copied })
}

fn unique_name(dir: &Path, name: &str) -> String {
    if !dir.join(name).exists() {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..).map(|n| format!("{stem} ({n}){ext}")).find(|c| !dir.join(c).exists()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezpieczne_laczenie_sciezek() {
        let d = Path::new("dane");
        assert_eq!(safe_join(d, "Drzewo/Jan/zdjecia/a.jpg"), Some(d.join("Drzewo/Jan/zdjecia/a.jpg")));
        for bad in ["../x", "/etc/x", "C:/Windows/x.exe", "a\\b", "", "a/../../b"] {
            assert!(safe_join(d, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn rodzaj_po_rozszerzeniu() {
        assert_eq!(guess_kind("a.JPG"), "Photo");
        assert_eq!(guess_kind("akt.pdf"), "Document");
        assert_eq!(guess_kind("dane.xyz"), "Other");
        assert_eq!(subfolder_for("Photo"), "zdjecia");
    }

    #[test]
    fn bezpieczna_nazwa() {
        assert_eq!(safe_file_name("akt: chrztu?.pdf"), "akt_ chrztu_.pdf");
        assert_eq!(safe_file_name("CON.txt"), "_CON.txt");
        assert_eq!(safe_file_name("..."), "plik");
    }

    #[test]
    fn kopiuje_do_wielu_folderow_bez_duplikatow() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let src = tmp.path().join("portret.jpg");
        fs::write(&src, b"BAJTY").unwrap();
        let folders = vec!["A/N/N_J".to_string(), "B/N/N_J".to_string()];
        let r = place_file(&data, &folders, 1, "zdjecia", &src).unwrap();
        assert_eq!(r.primary_path, "B/N/N_J/zdjecia/portret.jpg");
        assert_eq!(r.copied, 2);
        assert!(data.join("A/N/N_J/zdjecia/portret.jpg").is_file());
        // the same file a second time: nothing new
        let r2 = place_file(&data, &folders, 0, "zdjecia", &src).unwrap();
        assert_eq!(r2.copied, 0);
        assert_eq!(r2.primary_path, "A/N/N_J/zdjecia/portret.jpg");
        // different content, same name: numbering
        let src2 = tmp.path().join("inny").join("portret.jpg");
        fs::create_dir_all(src2.parent().unwrap()).unwrap();
        fs::write(&src2, b"INNE").unwrap();
        let r3 = place_file(&data, &folders, 0, "zdjecia", &src2).unwrap();
        assert_eq!(r3.primary_path, "A/N/N_J/zdjecia/portret (2).jpg");
    }
}
