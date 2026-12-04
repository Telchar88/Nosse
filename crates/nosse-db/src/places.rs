// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The place index: places from births, deaths, weddings, events and residences across the whole database (READ-ONLY).
//! Counts are DISTINCT people. When grouping, the key = the first segment of the text (up to ",", "/", ";"), without parentheses and without "dom 43",
//! without Polish characters and letter case — "Barwald Gorny" and "Barwałd Górny, Domus 83" are one village; the most
//! frequent variant is shown, preferring the spelling with Polish characters.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use uuid::Uuid;

use crate::repo::{uuid_of, Db, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlaceRow {
    pub name: String,
    pub people: usize,
    pub births: usize,
    pub deaths: usize,
    pub marriages: usize,
    pub events: usize,
    pub residences: usize,
}

fn fold(c: char) -> char {
    match c {
        'ą' => 'a',
        'ć' => 'c',
        'ę' => 'e',
        'ł' => 'l',
        'ń' => 'n',
        'ó' => 'o',
        'ś' => 's',
        'ź' | 'ż' => 'z',
        'ä' => 'a',
        'ö' => 'o',
        'ü' => 'u',
        'ß' => 's',
        c => c,
    }
}

/// The grouping key for variants of writing the same locality.
pub fn place_key(raw: &str) -> String {
    let first = raw.split([',', '/', ';']).next().unwrap_or("");
    let mut out = String::new();
    let mut depth = 0;
    for c in first.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let words: Vec<String> = out.split_whitespace().map(|w| w.to_lowercase().chars().map(fold).collect::<String>()).collect();
    // We cut off a trailing "dom 43" / "nr 12" / a bare number.
    let mut words = words;
    loop {
        let n = words.len();
        if n >= 2
            && words[n - 1].chars().all(|c| c.is_ascii_digit() || c == '/')
            && matches!(words[n - 2].as_str(), "dom" | "domus" | "nr" | "nro" | "no")
        {
            words.truncate(n - 2);
        } else if n >= 2 && words[n - 1].chars().all(|c| c.is_ascii_digit()) {
            words.pop();
        } else {
            break;
        }
    }
    words.join(" ")
}

#[derive(Default)]
struct Acc {
    variants: HashMap<String, usize>,
    people: HashSet<Uuid>,
    births: HashSet<Uuid>,
    deaths: HashSet<Uuid>,
    marriages: HashSet<Uuid>,
    events: HashSet<Uuid>,
    residences: HashSet<Uuid>,
}

impl Db {
    pub fn place_index(&self, group: bool) -> Result<Vec<PlaceRow>> {
        let mut map: BTreeMap<String, Acc> = BTreeMap::new();
        let mut add = |raw: &str, who: Uuid, kind: u8| {
            let raw = raw.trim();
            if raw.is_empty() {
                return;
            }
            let key = if group { place_key(raw) } else { raw.to_string() };
            if key.is_empty() {
                return;
            }
            let a = map.entry(key).or_default();
            *a.variants.entry(raw.to_string()).or_default() += 1;
            a.people.insert(who);
            match kind {
                0 => a.births.insert(who),
                1 => a.deaths.insert(who),
                2 => a.marriages.insert(who),
                3 => a.events.insert(who),
                _ => a.residences.insert(who),
            };
        };

        let q = |sql: &str, f: &mut dyn FnMut(String, String, String)| -> Result<()> {
            let mut st = self.conn.prepare(sql)?;
            let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
            for row in rows {
                let (a, b, c) = row?;
                f(a, b, c);
            }
            Ok(())
        };
        q("SELECT id, birth_place, death_place FROM persons WHERE deleted_at IS NULL", &mut |id, b, d| {
            let id = uuid_of(id);
            add(&b, id, 0);
            add(&d, id, 1);
        })?;
        q("SELECT person1_id, person2_id, place FROM relationships WHERE deleted_at IS NULL AND kind = 'Spouse'", &mut |a, b, place| {
            add(&place, uuid_of(a), 2);
            add(&place, uuid_of(b), 2);
        })?;
        q("SELECT person_id, place, '' FROM events WHERE deleted_at IS NULL", &mut |p, place, _| add(&place, uuid_of(p), 3))?;
        q("SELECT person_id, city, '' FROM residences WHERE deleted_at IS NULL", &mut |p, city, _| add(&city, uuid_of(p), 4))?;

        let mut rows: Vec<PlaceRow> = map
            .into_iter()
            .map(|(key, a)| {
                // The most frequent variant; on a tie the one with more non-ASCII characters (Polish characters), then alphabetically.
                let mut v: Vec<(&String, &usize)> = a.variants.iter().collect();
                v.sort_by(|x, y| {
                    y.1.cmp(x.1)
                        .then_with(|| y.0.chars().filter(|c| !c.is_ascii()).count().cmp(&x.0.chars().filter(|c| !c.is_ascii()).count()))
                        .then_with(|| x.0.cmp(y.0))
                });
                let first = v[0].0.split([',', '/', ';']).next().unwrap_or(v[0].0).trim().to_string();
                let name = if group {
                    if first.is_empty() {
                        key.clone()
                    } else {
                        first
                    }
                } else {
                    key.clone()
                };
                PlaceRow {
                    name,
                    people: a.people.len(),
                    births: a.births.len(),
                    deaths: a.deaths.len(),
                    marriages: a.marriages.len(),
                    events: a.events.len(),
                    residences: a.residences.len(),
                }
            })
            .collect();
        rows.sort_by(|a, b| b.people.cmp(&a.people).then_with(|| a.name.cmp(&b.name)));
        Ok(rows)
    }
}
