// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Books (directories of scans) and record reader bookmarks.
//! A book = a directory; on every explicit opening of a file from the directory the file list is refreshed (new ones added, vanished ones
//! marked `missing`, not deleted — OneDrive can be briefly unavailable, and an entry may have a bookmark). A `Stop` bookmark
//! ("I stopped here") replaces the previous one in that book; there can be many `ToCheck` ("come back here") ones.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use nosse_core::files::path_key;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::rawsync::RawRow;
use crate::repo::{Db, DbError, Result};

pub const SCAN_EXTENSIONS: [&str; 8] = ["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff", "webp"];

#[derive(Debug, Clone, Serialize)]
pub struct BookView {
    pub id: String,
    pub name: String,
    pub folder_path: String,
    /// The book's files in natural order (excluding vanished ones).
    pub files: Vec<String>,
    pub missing: usize,
    pub added: usize,
    /// The place remembered from the PREVIOUS work (before the current opening overwrites it).
    pub resume_file: Option<String>,
    pub resume_page: i64,
    pub is_new: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BookSummary {
    pub id: String,
    pub name: String,
    pub folder_path: String,
    pub file_count: i64,
    pub last_file_name: String,
    pub last_page: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookmarkRecord {
    pub id: Uuid,
    pub book_id: String,
    pub file_name: String,
    #[serde(default)]
    pub page: i64,
    /// `Stop` or `ToCheck`
    pub kind: String,
    #[serde(default)]
    pub note: String,
}

/// Natural order: "page2" before "page10"; letter case does not matter.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn chunks(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.to_lowercase().chars() {
            let d = c.is_ascii_digit();
            match out.last_mut() {
                Some((kind, text)) if *kind == d => text.push(c),
                _ => out.push((d, c.to_string())),
            }
        }
        out
    }
    let (ca, cb) = (chunks(a), chunks(b));
    for (x, y) in ca.iter().zip(cb.iter()) {
        let o = if x.0 && y.0 {
            let (nx, ny) = (x.1.trim_start_matches('0'), y.1.trim_start_matches('0'));
            nx.len().cmp(&ny.len()).then_with(|| nx.cmp(ny))
        } else {
            x.1.cmp(&y.1)
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    ca.len().cmp(&cb.len())
}

/// Scan files in a directory (no subdirectories) in natural order.
pub fn list_scan_files(folder: &Path) -> std::io::Result<Vec<String>> {
    let mut names: Vec<String> = std::fs::read_dir(folder)?
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| Path::new(n).extension().is_some_and(|x| SCAN_EXTENSIONS.contains(&x.to_string_lossy().to_lowercase().as_str())))
        .collect();
    names.sort_by(|a, b| natural_cmp(a, b));
    Ok(names)
}

/// A book's name from the directory; for a name of ≤ 4 characters we append the parent directory ("M", "U", "Z" say nothing).
pub fn suggest_book_name(folder: &Path) -> String {
    let own = folder.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if own.chars().count() <= 4 {
        if let Some(parent) = folder.parent().and_then(|p| p.file_name()) {
            return format!("{} / {own}", parent.to_string_lossy());
        }
    }
    own
}

fn text(r: &RawRow, k: &str) -> String {
    r.fields.get(k).cloned().flatten().unwrap_or_default()
}
fn num(r: &RawRow, k: &str) -> i64 {
    text(r, k).parse().unwrap_or(0)
}
fn row(id: String, fields: Vec<(&str, String)>) -> RawRow {
    let now = chrono::Utc::now().to_rfc3339();
    RawRow {
        id,
        created_at: now.clone(),
        modified_at: now,
        deleted_at: None,
        fields: fields.into_iter().map(|(k, v)| (k.to_string(), Some(v))).collect::<BTreeMap<_, _>>(),
    }
}

impl Db {
    fn live(&self, table: &str) -> Result<Vec<RawRow>> {
        Ok(self.raw_rows(table)?.into_iter().filter(|r| r.deleted_at.is_none()).collect())
    }

    /// Opens (creates) the book of directory `folder` with the current file list `names` (already sorted).
    pub fn scan_book_open(&self, folder: &str, name: &str, names: &[String]) -> Result<BookView> {
        self.with_transaction(|db| {
            let existing = db.live("scan_books")?.into_iter().find(|b| path_key(&text(b, "folder_path")) == path_key(folder));
            let is_new = existing.is_none();
            let mut book = existing.unwrap_or_else(|| {
                row(
                    Uuid::now_v7().to_string(),
                    vec![
                        ("folder_path", folder.into()),
                        ("name", name.into()),
                        ("file_count", "0".into()),
                        ("last_file_name", String::new()),
                        ("last_page", "1".into()),
                        ("last_opened_at", String::new()),
                    ],
                )
            });
            let resume_file = Some(text(&book, "last_file_name")).filter(|s| !s.is_empty());
            let resume_page = num(&book, "last_page").max(1);

            let known: Vec<RawRow> = db.live("scan_files")?.into_iter().filter(|f| text(f, "book_id") == book.id).collect();
            let known_names: HashMap<String, RawRow> = known.into_iter().map(|f| (text(&f, "file_name"), f)).collect();
            let present: HashSet<&String> = names.iter().collect();
            let mut added = 0;
            for (i, n) in names.iter().enumerate() {
                match known_names.get(n) {
                    Some(f) => {
                        if num(f, "sort_index") != i as i64 || num(f, "missing") != 0 {
                            let mut f2 = f.clone();
                            f2.fields.insert("sort_index".into(), Some(i.to_string()));
                            f2.fields.insert("missing".into(), Some("0".into()));
                            db.raw_upsert("scan_files", &f2)?;
                        }
                    }
                    None => {
                        added += 1;
                        db.raw_upsert(
                            "scan_files",
                            &row(
                                Uuid::now_v7().to_string(),
                                vec![
                                    ("book_id", book.id.clone()),
                                    ("file_name", n.clone()),
                                    ("sort_index", i.to_string()),
                                    ("missing", "0".into()),
                                ],
                            ),
                        )?;
                    }
                }
            }
            let mut missing = 0;
            for (n, f) in &known_names {
                if !present.contains(n) {
                    missing += 1;
                    if num(f, "missing") == 0 {
                        let mut f2 = f.clone();
                        f2.fields.insert("missing".into(), Some("1".into()));
                        db.raw_upsert("scan_files", &f2)?;
                    }
                }
            }
            book.fields.insert("file_count".into(), Some(names.len().to_string()));
            book.fields.insert("last_opened_at".into(), Some(chrono::Utc::now().to_rfc3339()));
            db.raw_upsert("scan_books", &book)?;
            Ok(BookView {
                id: book.id.clone(),
                name: text(&book, "name"),
                folder_path: folder.to_string(),
                files: names.to_vec(),
                missing,
                added: if is_new { 0 } else { added },
                resume_file,
                resume_page,
                is_new,
            })
        })
    }

    pub fn list_scan_books(&self) -> Result<Vec<BookSummary>> {
        let mut v: Vec<BookSummary> = self
            .live("scan_books")?
            .into_iter()
            .map(|b| BookSummary {
                id: b.id.clone(),
                name: text(&b, "name"),
                folder_path: text(&b, "folder_path"),
                file_count: num(&b, "file_count"),
                last_file_name: text(&b, "last_file_name"),
                last_page: num(&b, "last_page"),
            })
            .collect();
        v.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        Ok(v)
    }

    /// Remembers the working position (an auto-position while paging).
    pub fn scan_book_position(&self, book_id: &str, file: &str, page: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE scan_books SET last_file_name = ?2, last_page = ?3, last_opened_at = ?4, modified_at = ?4 WHERE id = ?1 AND deleted_at IS NULL",
            rusqlite::params![book_id, file, page.to_string(), chrono::Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn scan_book_rename(&self, book_id: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DbError::Invalid("Nazwa księgi nie może być pusta.".into()));
        }
        let mut b = self
            .live("scan_books")?
            .into_iter()
            .find(|b| b.id == book_id)
            .ok_or_else(|| DbError::Invalid("Nie ma takiej księgi.".into()))?;
        b.fields.insert("name".into(), Some(name.into()));
        self.raw_upsert("scan_books", &b)
    }

    pub fn list_bookmarks(&self, book_id: &str) -> Result<Vec<BookmarkRecord>> {
        let mut v: Vec<BookmarkRecord> = self
            .live("scan_bookmarks")?
            .into_iter()
            .filter(|b| text(b, "book_id") == book_id)
            .filter_map(|b| {
                Some(BookmarkRecord {
                    id: Uuid::parse_str(&b.id).ok()?,
                    book_id: text(&b, "book_id"),
                    file_name: text(&b, "file_name"),
                    page: num(&b, "page"),
                    kind: text(&b, "kind"),
                    note: text(&b, "note"),
                })
            })
            .collect();
        v.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| natural_cmp(&a.file_name, &b.file_name)).then(a.page.cmp(&b.page)));
        Ok(v)
    }

    /// Saves a bookmark; a new `Stop` replaces the previous one in that book.
    pub fn save_bookmark(&self, r: &BookmarkRecord) -> Result<()> {
        if r.kind != "Stop" && r.kind != "ToCheck" {
            return Err(DbError::Invalid("Nieznany rodzaj zakładki.".into()));
        }
        self.with_transaction(|db| {
            if r.kind == "Stop" {
                for old in db.live("scan_bookmarks")? {
                    if text(&old, "book_id") == r.book_id && text(&old, "kind") == "Stop" && old.id != r.id.to_string() {
                        db.conn.execute(
                            "UPDATE scan_bookmarks SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1",
                            rusqlite::params![old.id, chrono::Utc::now().to_rfc3339()],
                        )?;
                    }
                }
            }
            let mut rec = row(
                r.id.to_string(),
                vec![
                    ("book_id", r.book_id.clone()),
                    ("file_name", r.file_name.clone()),
                    ("page", r.page.to_string()),
                    ("kind", r.kind.clone()),
                    ("note", r.note.clone()),
                ],
            );
            if let Some(old) = db.raw_rows("scan_bookmarks")?.into_iter().find(|o| o.id == rec.id) {
                rec.created_at = old.created_at;
            }
            db.raw_upsert("scan_bookmarks", &rec)
        })
    }

    pub fn delete_bookmark(&self, id: Uuid) -> Result<()> {
        let t = chrono::Utc::now().to_rfc3339();
        self.conn
            .execute("UPDATE scan_bookmarks SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", rusqlite::params![id.to_string(), t])?;
        Ok(())
    }

    /// Surnames (current and maiden) of all people with occurrence counts, descending — a hint for reading a record.
    pub fn known_surnames(&self, limit: usize) -> Result<Vec<(String, usize)>> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for p in self.live("persons")? {
            for k in ["last_name", "maiden_name"] {
                let n = text(&p, k);
                let n = n.trim();
                if !n.is_empty() {
                    *counts.entry(n.to_string()).or_default() += 1;
                }
            }
        }
        let mut v: Vec<(String, usize)> = counts.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.truncate(limit);
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porzadek_naturalny() {
        let mut v = vec!["P10.jpg", "P2.jpg", "p1.jpg", "P02a.jpg"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["p1.jpg", "P2.jpg", "P02a.jpg", "P10.jpg"]);
    }

    #[test]
    fn nazwa_ksiegi_z_katalogu_nadrzednego_gdy_krotka() {
        assert_eq!(suggest_book_name(Path::new("D:/Ksiegi/Lipnica_Tom IV/M")), "Lipnica_Tom IV / M");
        assert_eq!(suggest_book_name(Path::new("D:/Ksiegi/Tom pierwszy")), "Tom pierwszy");
    }
}
