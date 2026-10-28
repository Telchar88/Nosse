// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use chrono::Utc;
use genea_core::folders;
use genea_db::{Db, DbError, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zip::write::SimpleFileOptions;

pub const FORMAT_NAME: &str = "genpak";
pub const FORMAT_VERSION: u32 = 1;

const MANIFEST: &str = "manifest.json";
pub(crate) const DATABASE: &str = "dane.sqlite";
pub(crate) const FILES_DIR: &str = "pliki/";
const DB_FILE: &str = "genea.sqlite";

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("błąd pliku: {0}")]
    Io(#[from] io::Error),
    #[error("błąd archiwum ZIP: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("błąd manifestu: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Db(#[from] DbError),
    #[error("{0}")]
    Invalid(String),
}

pub(crate) type Result<T> = std::result::Result<T, SyncError>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub format_version: u32,
    /// Wersja schematu bazy w `dane.sqlite` (`PRAGMA user_version`).
    pub schema_version: u32,
    pub created_at: String,
    /// Identyfikator bazy źródłowej (`meta.db_id`).
    pub source_db_id: String,
    pub source_app: String,
    pub source_platform: String,
    pub file_count: u64,
    /// Identyfikator tego eksportu (baza zapamiętuje swój stan z tej chwili).
    #[serde(default)]
    pub export_id: String,
    /// Jeśli źródło jest kopią zaimportowaną z innej bazy: identyfikator tamtej bazy i jej eksportu.
    #[serde(default)]
    pub origin_db_id: Option<String>,
    #[serde(default)]
    pub origin_export_id: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct ExportReport {
    pub files: u64,
    pub bytes: u64,
    /// Pliki zarejestrowane w bazie, których nie ma na dysku (pominięte w paczce).
    pub missing: Vec<String>,
    /// Pliki, których skrót na dysku różni się od zapisanego w bazie (dołączone mimo to).
    pub hash_mismatch: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct ImportReport {
    pub manifest: Manifest,
    pub files: u64,
    pub new_db_id: Uuid,
}

pub(crate) fn sha256_file(path: &Path) -> io::Result<String> {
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

/// Sprawdza, że ścieżka z bazy/paczki jest względna i nie wychodzi poza katalog danych.
pub(crate) fn safe_relative(rel: &str) -> Result<PathBuf> {
    let p = Path::new(rel);
    let ok = !rel.is_empty() && !rel.contains('\\') && p.components().all(|c| matches!(c, Component::Normal(_)));
    if ok {
        Ok(p.to_path_buf())
    } else {
        Err(SyncError::Invalid(format!("Niebezpieczna ścieżka w paczce: „{rel}”.")))
    }
}

pub(crate) fn temp_path(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("genea_{tag}_{}", Uuid::now_v7()))
}

/// Zapisuje paczkę `.genpak`: kopia bazy + wszystkie zarejestrowane pliki.
pub fn export_genpak(db: &Db, data_dir: &Path, out: &Path) -> Result<ExportReport> {
    if out.exists() {
        return Err(SyncError::Invalid("Plik docelowy już istnieje.".into()));
    }
    let snapshot = temp_path("export.sqlite");
    db.backup_to(&snapshot)?;
    {
        // paczka niesie dane, a nie historię wymiany tej bazy
        let copy = Db::open(&snapshot)?;
        copy.clear_sync_tables()?;
    }
    let export_id = db.sync_export_save()?;
    let tmp_out = out.with_extension("genpak.part");
    let result = write_pack(db, data_dir, &snapshot, &tmp_out, &export_id);
    let _ = fs::remove_file(&snapshot);
    match result {
        Ok(report) => {
            fs::rename(&tmp_out, out)?;
            Ok(report)
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp_out);
            Err(e)
        }
    }
}

fn write_pack(db: &Db, data_dir: &Path, snapshot: &Path, tmp_out: &Path, export_id: &str) -> Result<ExportReport> {
    let mut zip = zip::ZipWriter::new(File::create(tmp_out)?);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut report = ExportReport::default();

    for m in db.list_media_files()? {
        let rel = safe_relative(&m.file_path)?;
        let abs = data_dir.join(&rel);
        if !abs.is_file() {
            report.missing.push(m.file_path);
            continue;
        }
        if sha256_file(&abs)? != m.sha256 {
            report.hash_mismatch.push(m.file_path.clone());
        }
        zip.start_file(format!("{FILES_DIR}{}", m.file_path), opts)?;
        let mut f = File::open(&abs)?;
        report.bytes += io::copy(&mut f, &mut zip)?;
        report.files += 1;
    }

    zip.start_file(DATABASE, opts)?;
    io::copy(&mut File::open(snapshot)?, &mut zip)?;

    let manifest = Manifest {
        format: FORMAT_NAME.into(),
        format_version: FORMAT_VERSION,
        schema_version: SCHEMA_VERSION,
        created_at: Utc::now().to_rfc3339(),
        source_db_id: db.db_id()?.to_string(),
        source_app: "genea-rust".into(),
        source_platform: std::env::consts::OS.into(),
        file_count: report.files,
        export_id: export_id.to_string(),
        origin_db_id: db.get_meta("origin_db_id")?,
        origin_export_id: db.get_meta("origin_export_id")?,
    };
    zip.start_file(MANIFEST, opts)?;
    zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    zip.finish()?;
    Ok(report)
}

/// Czyta i sprawdza manifest paczki (bez rozpakowywania reszty).
pub fn read_manifest(genpak: &Path) -> Result<Manifest> {
    let mut zip = zip::ZipArchive::new(File::open(genpak)?)?;
    let mut s = String::new();
    zip.by_name(MANIFEST)
        .map_err(|_| SyncError::Invalid("To nie jest paczka .genpak (brak manifest.json).".into()))?
        .read_to_string(&mut s)?;
    let m: Manifest = serde_json::from_str(&s)?;
    if m.format != FORMAT_NAME {
        return Err(SyncError::Invalid(format!("Nieznany format paczki: „{}”.", m.format)));
    }
    if m.format_version > FORMAT_VERSION {
        return Err(SyncError::Invalid(format!(
            "Paczka ma nowszy format (v{}) niż ta wersja programu (v{FORMAT_VERSION}).",
            m.format_version
        )));
    }
    if m.schema_version > SCHEMA_VERSION {
        return Err(SyncError::Invalid(format!(
            "Paczka ma nowszy schemat bazy (v{}) niż ta wersja programu (v{SCHEMA_VERSION}).",
            m.schema_version
        )));
    }
    Ok(m)
}

/// Pełny import 1:1 do PUSTEGO katalogu danych (bez istniejącej bazy). Rozpakowuje pliki
/// z weryfikacją SHA-256, odtwarza foldery osób i nadaje kopii nowy `db_id`
/// (poprzedni zapisuje jako `origin_db_id`).
pub fn import_full(genpak: &Path, data_dir: &Path) -> Result<ImportReport> {
    let manifest = read_manifest(genpak)?;
    let db_path = data_dir.join(DB_FILE);
    if db_path.exists() {
        return Err(SyncError::Invalid("W katalogu danych jest już baza. Pełny import działa tylko do pustej bazy.".into()));
    }
    fs::create_dir_all(data_dir)?;
    let mut zip = zip::ZipArchive::new(File::open(genpak)?)?;

    // 1. baza do pliku tymczasowego (migracje przy otwarciu podnoszą starszy schemat)
    let staged = temp_path("import.sqlite");
    io::copy(&mut zip.by_name(DATABASE)?, &mut File::create(&staged)?)?;
    let db = Db::open(&staged)?;
    let origin = db.db_id()?;
    let new_id = Uuid::now_v7();
    db.set_meta("origin_db_id", &origin.to_string())?;
    if !manifest.export_id.is_empty() {
        db.set_meta("origin_export_id", &manifest.export_id)?;
    }
    db.set_meta("db_id", &new_id.to_string())?;
    // punkt wyjścia dla przyszłych porównań z bazą źródłową: obie bazy są teraz identyczne
    db.sync_base_seed_from_self(&origin.to_string())?;
    let media = db.list_media_files()?;
    let folders_list = db.list_person_folders()?;

    // 2. pliki, z weryfikacją skrótu
    let mut written: Vec<PathBuf> = Vec::new();
    let outcome = (|| -> Result<u64> {
        let mut count = 0;
        for m in &media {
            let rel = safe_relative(&m.file_path)?;
            let dest = data_dir.join(&rel);
            let mut entry = match zip.by_name(&format!("{FILES_DIR}{}", m.file_path)) {
                Ok(e) => e,
                Err(_) => continue, // plik był wymieniony jako brakujący już przy eksporcie
            };
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            if dest.exists() {
                return Err(SyncError::Invalid(format!("Plik już istnieje: {}", m.file_path)));
            }
            let mut out = File::create(&dest)?;
            written.push(dest.clone());
            io::copy(&mut entry, &mut out)?;
            drop(out);
            if sha256_file(&dest)? != m.sha256 {
                return Err(SyncError::Invalid(format!("Uszkodzony plik w paczce (zły skrót): {}", m.file_path)));
            }
            count += 1;
        }
        for f in &folders_list {
            let base = data_dir.join(safe_relative(f)?);
            for sub in folders::SUBFOLDERS {
                fs::create_dir_all(base.join(sub))?;
            }
        }
        Ok(count)
    })();

    drop(db);
    match outcome {
        Ok(files) => {
            if fs::rename(&staged, &db_path).is_err() {
                fs::copy(&staged, &db_path)?;
                fs::remove_file(&staged)?;
            }
            Ok(ImportReport { manifest, files, new_db_id: new_id })
        }
        Err(e) => {
            for f in written {
                let _ = fs::remove_file(f);
            }
            let _ = fs::remove_file(&staged);
            Err(e)
        }
    }
}
