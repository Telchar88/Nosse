// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Mapa pokrycia przodków (tylko ODCZYT). Przodkowie osoby w numeracji Ahnentafel (osoba 1; ojciec 2n, matka 2n+1)
//! do wskazanej liczby pokoleń WSTECZ (0 = sama osoba, 1 = rodzice, 2 = dziadkowie…). Przy urodzeniu, ślubie rodziców (z drugim rodzicem) i zgonie podaje poziom
//! udokumentowania: akt w plikach (plik istnieje na dysku) > źródło przy fakcie > sama data > brak.
//! Nieznani przodkowie są LUKAMI (celem poszukiwań). Port „Mapy pokrycia przodków” wersji Windows (pkt 65).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use genea_core::extract_year;
use serde::Serialize;
use uuid::Uuid;

use crate::repo::{uuid_of, Db, Result};

/// "certificate" | "source" | "date" | "none" | "na" (nie dotyczy).
pub type Level = &'static str;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AncestorRow {
    /// Numer Ahnentafel (1 = osoba wyjściowa).
    pub number: u32,
    pub generation: u32,
    /// None = luka (przodek nieznany).
    pub person_id: Option<Uuid>,
    pub name: String,
    pub birth_date: String,
    pub birth: Level,
    /// Ślub rodziców tej osoby liczony przy KAŻDYM z nich (para = 2n, 2n+1); "na", gdy brakuje któregoś z rodziców.
    pub marriage: Level,
    pub death: Level,
    pub death_date: String,
}

struct Person {
    id: Uuid,
    name: String,
    birth_date: String,
    birth_year: Option<i32>,
    death_date: String,
}

fn best(levels: &[Level]) -> Level {
    for want in ["certificate", "source", "date"] {
        if levels.contains(&want) {
            return want;
        }
    }
    "none"
}

impl Db {
    pub fn ancestor_coverage(&self, root: Uuid, max_generations: u32, data_dir: &Path, current_year: i32) -> Result<Vec<AncestorRow>> {
        // Wszystko wczytujemy raz (kilkaset–kilka tysięcy osób to ułamek sekundy).
        let mut persons: HashMap<Uuid, Person> = HashMap::new();
        let mut gender: HashMap<Uuid, String> = HashMap::new();
        {
            let mut st = self.conn.prepare(
                "SELECT id, first_name, last_name, gender, birth_date, birth_year, death_date FROM persons WHERE deleted_at IS NULL",
            )?;
            let rows = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<i32>>(5)?,
                    r.get::<_, String>(6)?,
                ))
            })?;
            for row in rows {
                let (id, first, last, g, bd, by, dd) = row?;
                let id = uuid_of(id);
                gender.insert(id, g);
                persons.insert(
                    id,
                    Person { id, name: format!("{last} {first}").trim().to_string(), birth_date: bd, birth_year: by, death_date: dd },
                );
            }
        }
        // Rodzice: ojciec = pierwszy rodzic niebędący kobietą, matka = pierwszy rodzic płci żeńskiej.
        let mut parents: HashMap<Uuid, (Option<Uuid>, Option<Uuid>)> = HashMap::new();
        let mut spouses: HashMap<(Uuid, Uuid), (String, bool)> = HashMap::new(); // (mąż, żona) -> (data, ma źródło)
        {
            let mut st = self.conn.prepare(
                "SELECT person1_id, person2_id, kind, date, source_id FROM relationships WHERE deleted_at IS NULL ORDER BY created_at, id",
            )?;
            let rows = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })?;
            for row in rows {
                let (a, b, kind, date, src) = row?;
                let (a, b) = (uuid_of(a), uuid_of(b));
                match kind.as_str() {
                    "ParentChild" => {
                        let e = parents.entry(b).or_default();
                        if gender.get(&a).map(String::as_str) == Some("Female") {
                            e.1.get_or_insert(a);
                        } else {
                            e.0.get_or_insert(a);
                        }
                    }
                    "Spouse" => {
                        spouses.insert((a, b), (date, src.is_some_and(|s| !s.is_empty())));
                    }
                    _ => {}
                }
            }
        }
        // Zdarzenia ze źródłem i akty w plikach (istniejące na dysku).
        let mut event_src: HashSet<(Uuid, &'static str)> = HashSet::new(); // (osoba, "birth"|"death")
        {
            let mut st = self.conn.prepare(
                "SELECT person_id, kind, source_id FROM events WHERE deleted_at IS NULL AND source_id IS NOT NULL AND source_id <> ''",
            )?;
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (p, kind) = row?;
                let p = uuid_of(p);
                match kind.as_str() {
                    "Baptism" | "Birth" => event_src.insert((p, "birth")),
                    "Death" | "Burial" => event_src.insert((p, "death")),
                    _ => false,
                };
            }
        }
        let mut certs: HashSet<(Uuid, String)> = HashSet::new();
        {
            let mut st = self.conn.prepare(
                "SELECT person_id, certificate_type, file_path FROM media_files WHERE deleted_at IS NULL AND certificate_type <> 'None'",
            )?;
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
            for row in rows {
                let (p, cert, path) = row?;
                if data_dir.join(&path).is_file() {
                    certs.insert((uuid_of(p), cert));
                }
            }
        }
        let has_event_death_burial_source = |p: &Uuid| event_src.contains(&(*p, "death"));

        let mut rows: Vec<AncestorRow> = Vec::new();
        let mut queue: Vec<(u32, Option<Uuid>)> = vec![(1, Some(root))];
        let mut qi = 0;
        while qi < queue.len() {
            let (number, id) = queue[qi];
            qi += 1;
            let generation = 31 - number.leading_zeros(); // 0 = osoba wyjściowa, 1 = rodzice (2–3), 2 = dziadkowie (4–7), ...
            if generation > max_generations {
                continue;
            }
            let Some(p) = id.and_then(|i| persons.get(&i)) else {
                rows.push(AncestorRow {
                    number,
                    generation,
                    person_id: None,
                    name: String::new(),
                    birth_date: String::new(),
                    birth: "none",
                    marriage: "na",
                    death: "na",
                    death_date: String::new(),
                });
                continue;
            };
            let (father, mother) = parents.get(&p.id).copied().unwrap_or_default();
            if generation < max_generations {
                queue.push((number * 2, father));
                queue.push((number * 2 + 1, mother));
            }
            // Urodzenie.
            let birth_year = extract_year(&p.birth_date).or(p.birth_year);
            let mut lv: Vec<Level> = Vec::new();
            if certs.contains(&(p.id, "BirthCertificate".into())) {
                lv.push("certificate");
            }
            if event_src.contains(&(p.id, "birth")) {
                lv.push("source");
            }
            if !p.birth_date.trim().is_empty() || p.birth_year.is_some() {
                lv.push("date");
            }
            let birth = best(&lv);
            // Zgon.
            let mut dl: Vec<Level> = Vec::new();
            if certs.contains(&(p.id, "DeathCertificate".into())) {
                dl.push("certificate");
            }
            if has_event_death_burial_source(&p.id) {
                dl.push("source");
            }
            if !p.death_date.trim().is_empty() {
                dl.push("date");
            }
            let death = if dl.is_empty() && birth_year.is_some_and(|y| y > current_year - 100) { "na" } else { best(&dl) };
            // Ślub liczymy niżej, dla pary (2n, 2n+1) raz, i wpisujemy do obu wierszy.
            let marriage = "na";
            rows.push(AncestorRow {
                number,
                generation,
                person_id: Some(p.id),
                name: p.name.clone(),
                birth_date: p.birth_date.clone(),
                birth,
                marriage,
                death,
                death_date: p.death_date.clone(),
            });
        }
        // Ślub: dla pary (2n, 2n+1) liczymy poziom raz i wpisujemy do obu wierszy.
        let index: HashMap<u32, usize> = rows.iter().enumerate().map(|(i, r)| (r.number, i)).collect();
        let nums: Vec<u32> = rows.iter().map(|r| r.number).filter(|n| *n >= 2 && n % 2 == 0).collect();
        for f in nums {
            let (Some(&fi), Some(&mi)) = (index.get(&f), index.get(&(f + 1))) else { continue };
            let (Some(fid), Some(mid)) = (rows[fi].person_id, rows[mi].person_id) else { continue };
            let mut lv: Vec<Level> = Vec::new();
            if certs.contains(&(fid, "MarriageCertificate".into())) || certs.contains(&(mid, "MarriageCertificate".into())) {
                lv.push("certificate");
            }
            if let Some((date, has_src)) = spouses.get(&(fid, mid)).or_else(|| spouses.get(&(mid, fid))) {
                if *has_src {
                    lv.push("source");
                }
                if !date.trim().is_empty() {
                    lv.push("date");
                }
            }
            let level = best(&lv);
            rows[fi].marriage = level;
            rows[mi].marriage = level;
        }
        rows.sort_by_key(|r| r.number);
        Ok(rows)
    }
}
