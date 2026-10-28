// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Odciski twarzy i ramki twarzy na zdjęciach — tabele `face_embeddings` i `photo_face_marks`, WSPÓLNE z aplikacją do zdjęć
//! („Genea Foto”). Wektor = float32 little-endian w base64. Odciski z RÓŻNYCH modeli są nieporównywalne, dlatego każdy ma `model_name`.
//! Zapisujemy wyłącznie odciski POTWIERDZONE przez człowieka; odrzucenie podpowiedzi to odcisk `is_negative`.

use std::collections::BTreeMap;

use base64::Engine;
use serde::Serialize;

use crate::rawsync::RawRow;
use crate::repo::{now, Db, Result};

#[derive(Debug, Clone, Serialize)]
pub struct FaceEmbedding {
    pub id: String,
    pub person_id: String,
    pub model_name: String,
    pub vector: Vec<f32>,
    pub is_negative: bool,
    pub confirmed: bool,
    pub source_file: String,
    pub created_by: String,
    pub created_at: String,
}

fn text(r: &RawRow, k: &str) -> String {
    r.fields.get(k).cloned().flatten().unwrap_or_default()
}

pub fn vector_to_b64(v: &[f32]) -> String {
    base64::engine::general_purpose::STANDARD.encode(v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>())
}

pub fn vector_from_b64(s: &str) -> Vec<f32> {
    base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .unwrap_or_default()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn new_row(fields: Vec<(&str, String)>) -> RawRow {
    let t = now();
    RawRow {
        id: uuid::Uuid::now_v7().to_string(),
        created_at: t.clone(),
        modified_at: t,
        deleted_at: None,
        fields: fields.into_iter().map(|(k, v)| (k.to_string(), Some(v))).collect::<BTreeMap<_, _>>(),
    }
}

impl Db {
    /// Odciski (bez usuniętych). `model` = tylko z tego modelu (do porównań); `None` = wszystkie (np. okno „Pamięć twarzy”).
    pub fn list_face_embeddings(&self, model: Option<&str>) -> Result<Vec<FaceEmbedding>> {
        Ok(self
            .raw_rows("face_embeddings")?
            .into_iter()
            .filter(|r| r.deleted_at.is_none())
            .filter(|r| model.is_none_or(|m| text(r, "model_name") == m))
            .map(|r| FaceEmbedding {
                vector: vector_from_b64(&text(&r, "vector_b64")),
                person_id: text(&r, "person_id"),
                model_name: text(&r, "model_name"),
                is_negative: text(&r, "is_negative") == "1",
                confirmed: text(&r, "confirmed") == "1",
                source_file: text(&r, "source_file"),
                created_by: text(&r, "created_by"),
                created_at: r.created_at,
                id: r.id,
            })
            .collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_face_embedding(
        &self,
        person_id: &str,
        model: &str,
        vector: &[f32],
        quality: f32,
        source_file: &str,
        face_box: &str,
        created_by: &str,
        negative: bool,
    ) -> Result<String> {
        let row = new_row(vec![
            ("person_id", person_id.into()),
            ("model_name", model.into()),
            ("dim", vector.len().to_string()),
            ("vector_b64", vector_to_b64(vector)),
            ("is_negative", (negative as i32).to_string()),
            ("confirmed", (!negative as i32).to_string()),
            ("quality", quality.to_string()),
            ("source_file", source_file.into()),
            ("face_box", face_box.into()),
            ("created_by", created_by.into()),
        ]);
        self.raw_upsert("face_embeddings", &row)?;
        Ok(row.id)
    }

    pub fn delete_face_embedding(&self, id: &str) -> Result<()> {
        self.conn.execute("UPDATE face_embeddings SET deleted_at = ?2, modified_at = ?2 WHERE id = ?1", rusqlite::params![id, now()])?;
        Ok(())
    }

    /// Ramka twarzy osoby na zdjęciu o danej TREŚCI (rozmiar + SHA-256 szesnastkowo wielkimi literami — jak `PhotoFaceService::identify`
    /// w aplikacji Genea). Jedna ramka na osobę na zdjęciu: istniejąca jest aktualizowana.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_face_mark(
        &self,
        person_id: &str,
        file_length: u64,
        file_hash: &str,
        file_name: &str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> Result<()> {
        let existing = self.raw_rows("photo_face_marks")?.into_iter().find(|r| {
            r.deleted_at.is_none()
                && text(r, "person_id") == person_id
                && text(r, "file_hash").eq_ignore_ascii_case(file_hash)
                && text(r, "file_length") == file_length.to_string()
        });
        let mut row = existing.unwrap_or_else(|| new_row(vec![("person_id", person_id.into())]));
        for (k, v) in [
            ("file_length", file_length.to_string()),
            ("file_hash", file_hash.to_uppercase()),
            ("file_name", file_name.into()),
            ("x", x.to_string()),
            ("y", y.to_string()),
            ("w", w.to_string()),
            ("h", h.to_string()),
        ] {
            row.fields.insert(k.into(), Some(v));
        }
        self.raw_upsert("photo_face_marks", &row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odciski_i_ramki_zapis_odczyt_i_aktualizacja() {
        let db = Db::open_in_memory().unwrap();
        let v = vec![0.5f32, -0.25, 1.0];
        let id = db.add_face_embedding("p1", "sface_2021dec", &v, 0.9, "a.jpg", "1,2,3,4", "test", false).unwrap();
        db.add_face_embedding("p2", "inny_model", &v, 0.9, "b.jpg", "", "test", true).unwrap();
        let all = db.list_face_embeddings(None).unwrap();
        assert_eq!(all.len(), 2);
        let mine = db.list_face_embeddings(Some("sface_2021dec")).unwrap();
        assert_eq!((mine.len(), mine[0].vector.clone(), mine[0].confirmed, mine[0].is_negative), (1, v, true, false));
        assert!(db.list_face_embeddings(Some("inny_model")).unwrap()[0].is_negative);
        db.delete_face_embedding(&id).unwrap();
        assert_eq!(db.list_face_embeddings(None).unwrap().len(), 1);
        // ramka: ponowny zapis tego samego zdjęcia i osoby aktualizuje, a nie dubluje
        db.upsert_face_mark("p1", 1000, "abcd", "a.jpg", 1, 2, 3, 4).unwrap();
        db.upsert_face_mark("p1", 1000, "ABCD", "a.jpg", 10, 20, 30, 40).unwrap();
        let marks: Vec<_> = db.raw_rows("photo_face_marks").unwrap().into_iter().filter(|r| r.deleted_at.is_none()).collect();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].fields["x"].as_deref(), Some("10"));
        assert_eq!(marks[0].fields["file_hash"].as_deref(), Some("ABCD"));
    }
}
