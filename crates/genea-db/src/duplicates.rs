// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Wyszukiwanie możliwych duplikatów osób w drzewie (tylko ODCZYT). Zasady z wersji Windows (pkt 50 jej opisu):
//! samo imię + nazwisko daje prawie wyłącznie fałszywe trafienia (np. pięciu różnych „Jan Kowalski”), więc rozstrzyga
//! DATA URODZENIA. Pewność jest stopniowana: `high` = identyczna data urodzenia, `medium` = ten sam rok przy innym zapisie
//! daty, `low` = u obu brak jakiejkolwiek daty. Osoby o RÓŻNYCH latach nie są zgłaszane. Dwa różne, niepuste nazwiska
//! panieńskie obniżają pewność do `low` i dodają ostrzeżenie. „1900 bez daty” to wartość domyślna, nie rocznik.

use std::collections::HashMap;

use genea_core::extract_year;
use serde::Serialize;
use uuid::Uuid;

use crate::repo::{uuid_of, Db, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DupPerson {
    pub id: Uuid,
    pub name: String,
    pub maiden_name: String,
    pub birth_date: String,
    pub death_date: String,
    pub birth_place: String,
    /// Liczba powiązań rodzinnych i plików — do wyboru, który rekord jest „główny”.
    pub relations: usize,
    pub files: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DupGroup {
    /// "high" | "medium" | "low"
    pub confidence: &'static str,
    /// Kod ostrzeżenia (`maiden_names_differ`) albo puste.
    pub warning: &'static str,
    pub people: Vec<DupPerson>,
}

struct Cand {
    p: DupPerson,
    key: String,
    year: Option<i32>,
    no_date: bool,
}

fn find(parent: &mut Vec<usize>, x: usize) -> usize {
    if parent[x] != x {
        let r = find(parent, parent[x]);
        parent[x] = r;
    }
    parent[x]
}

fn level(a: &Cand, b: &Cand) -> Option<u8> {
    // 3 = high, 2 = medium, 1 = low
    let (da, db) = (a.p.birth_date.trim().to_lowercase(), b.p.birth_date.trim().to_lowercase());
    if !da.is_empty() && da == db {
        return Some(3);
    }
    match (a.year, b.year) {
        (Some(x), Some(y)) => (x == y).then_some(2),
        (None, None) if a.no_date && b.no_date => Some(1),
        _ => None,
    }
}

impl Db {
    pub fn possible_duplicates(&self, tree_id: Uuid) -> Result<Vec<DupGroup>> {
        let mut st = self.conn.prepare(
            "SELECT p.id, p.first_name, p.last_name, p.maiden_name, p.birth_date, p.birth_year, p.death_date, p.birth_place,
                    (SELECT COUNT(*) FROM relationships r WHERE r.deleted_at IS NULL AND (r.person1_id = p.id OR r.person2_id = p.id)),
                    (SELECT COUNT(*) FROM media_files m WHERE m.deleted_at IS NULL AND m.person_id = p.id)
               FROM persons p WHERE p.deleted_at IS NULL AND p.id IN (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)",
        )?;
        let rows = st.query_map([tree_id.to_string()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<i32>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, i64>(9)?,
            ))
        })?;
        let mut by_name: HashMap<String, Vec<Cand>> = HashMap::new();
        for row in rows {
            let (id, first, last, maiden, bdate, byear, ddate, bplace, rels, files) = row?;
            let from_date = extract_year(&bdate);
            let suspicious = from_date.is_none() && byear == Some(1900);
            let year = from_date.or(if suspicious { None } else { byear });
            let key = format!("{}|{}", first.trim().to_lowercase(), last.trim().to_lowercase());
            if key == "|" {
                continue;
            }
            let no_date = bdate.trim().is_empty() && year.is_none();
            by_name.entry(key.clone()).or_default().push(Cand {
                p: DupPerson {
                    id: uuid_of(id),
                    name: format!("{} {}", last.trim(), first.trim()).trim().to_string(),
                    maiden_name: maiden,
                    birth_date: bdate,
                    death_date: ddate,
                    birth_place: bplace,
                    relations: rels as usize,
                    files: files as usize,
                },
                key,
                year,
                no_date,
            });
        }

        let mut groups = Vec::new();
        for (_, list) in by_name.into_iter().filter(|(_, l)| l.len() > 1) {
            let n = list.len();
            let mut parent: Vec<usize> = (0..n).collect();
            let mut weakest: HashMap<usize, u8> = HashMap::new();
            let mut links: Vec<(usize, usize, u8)> = Vec::new();
            for i in 0..n {
                for j in i + 1..n {
                    if let Some(l) = level(&list[i], &list[j]) {
                        links.push((i, j, l));
                        let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                        if ri != rj {
                            parent[ri] = rj;
                        }
                    }
                }
            }
            for (i, _, l) in &links {
                let r = find(&mut parent, *i);
                weakest.entry(r).and_modify(|w| *w = (*w).min(*l)).or_insert(*l);
            }
            let mut comps: HashMap<usize, Vec<usize>> = HashMap::new();
            for i in 0..n {
                let r = find(&mut parent, i);
                if weakest.contains_key(&r) {
                    comps.entry(r).or_default().push(i);
                }
            }
            for (root, idx) in comps.into_iter().filter(|(_, v)| v.len() > 1) {
                let mut conf = weakest[&root];
                let maidens: std::collections::HashSet<String> =
                    idx.iter().map(|&i| list[i].p.maiden_name.trim().to_lowercase()).filter(|m| !m.is_empty()).collect();
                let mut warning = "";
                if maidens.len() > 1 {
                    conf = 1;
                    warning = "maiden_names_differ";
                }
                let mut people: Vec<DupPerson> = idx.iter().map(|&i| list[i].p.clone()).collect();
                people.sort_by(|a, b| b.relations.cmp(&a.relations).then_with(|| b.files.cmp(&a.files)).then_with(|| a.id.cmp(&b.id)));
                let _ = &list[idx[0]].key;
                groups.push(DupGroup {
                    confidence: match conf {
                        3 => "high",
                        2 => "medium",
                        _ => "low",
                    },
                    warning,
                    people,
                });
            }
        }
        let rank = |c: &str| match c {
            "high" => 0,
            "medium" => 1,
            _ => 2,
        };
        groups.sort_by(|a, b| rank(a.confidence).cmp(&rank(b.confidence)).then_with(|| a.people[0].name.cmp(&b.people[0].name)));
        Ok(groups)
    }
}
