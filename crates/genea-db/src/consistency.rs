// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Kontrola danych drzewa: szuka SPRZECZNOŚCI (błędów), a nie braków. Nic nie zapisuje.
//! Port zasad „Kontroli danych” z wersji Windows (pkt 48a jej opisu). Daty są tekstem, więc porównujemy TYLKO te,
//! z których udało się odczytać ROK; „ok. 1918” nie powoduje fałszywych alarmów, po prostu bywa pomijane.

use std::collections::HashMap;

use genea_core::extract_year;
use serde::Serialize;
use uuid::Uuid;

use crate::repo::{uuid_of, Db, Result};

/// Kod problemu + argumenty do tłumaczenia po stronie interfejsu (klucze `chk.<kod>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub person_id: Uuid,
    pub person_name: String,
    pub code: &'static str,
    /// "error" (sprzeczność), "warning" (podejrzane), "info" (do wiadomości).
    pub severity: &'static str,
    pub args: Vec<String>,
}

struct P {
    id: Uuid,
    name: String,
    gender: String,
    birth: Option<i32>,
    death: Option<i32>,
    /// Pole „rok urodzenia” różne od roku z daty (osobna kategoria).
    year_field_mismatch: Option<(i32, i32)>,
    /// „1900” bez daty: wartość domyślna starej kontrolki, a nie wiedza — nie wyciągamy z niej wniosków.
    suspicious_default_year: bool,
}

const MAX_AGE: i32 = 120;
const MIN_PARENT_AGE: i32 = 13;
const MAX_MOTHER_AGE: i32 = 55;
const MIN_MARRIAGE_AGE: i32 = 14;

impl Db {
    pub fn consistency_check(&self, tree_id: Uuid) -> Result<Vec<Issue>> {
        let mut st = self.conn.prepare(
            "SELECT id, first_name, last_name, gender, birth_date, birth_year, death_date FROM persons
              WHERE deleted_at IS NULL AND id IN (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)",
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
            ))
        })?;
        let mut people: HashMap<Uuid, P> = HashMap::new();
        for row in rows {
            let (id, first, last, gender, bdate, byear, ddate) = row?;
            let from_date = extract_year(&bdate);
            let suspicious = from_date.is_none() && byear == Some(1900);
            let birth = from_date.or(if suspicious { None } else { byear });
            let mismatch = match (from_date, byear) {
                (Some(d), Some(f)) if d != f => Some((d, f)),
                _ => None,
            };
            let id = uuid_of(id);
            people.insert(
                id,
                P {
                    id,
                    name: format!("{last} {first}").trim().to_string(),
                    gender,
                    birth,
                    death: extract_year(&ddate),
                    year_field_mismatch: mismatch,
                    suspicious_default_year: suspicious,
                },
            );
        }

        let mut issues: Vec<Issue> = Vec::new();
        let mut push = |p: &P, code: &'static str, severity: &'static str, args: Vec<String>| {
            issues.push(Issue { person_id: p.id, person_name: p.name.clone(), code, severity, args });
        };
        let y = |v: i32| v.to_string();

        // Pojedyncze osoby.
        for p in people.values() {
            if let (Some(b), Some(d)) = (p.birth, p.death) {
                if d < b {
                    push(p, "death_before_birth", "error", vec![y(b), y(d)]);
                } else if d - b > MAX_AGE {
                    push(p, "age_over_120", "warning", vec![y(d - b)]);
                }
            }
            if let Some((from_date, field)) = p.year_field_mismatch {
                push(p, "year_field_mismatch", "warning", vec![y(field), y(from_date)]);
            }
            if p.suspicious_default_year {
                push(p, "default_year_1900", "info", vec![]);
            }
        }

        // Relacje między osobami z drzewa.
        let mut st = self.conn.prepare(
            "SELECT person1_id, person2_id, kind, date FROM relationships WHERE deleted_at IS NULL
                AND person1_id IN (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)
                AND person2_id IN (SELECT person_id FROM tree_persons WHERE tree_id = ?1 AND deleted_at IS NULL)",
        )?;
        let rels: Vec<(Uuid, Uuid, String, String)> = st
            .query_map([tree_id.to_string()], |r| Ok((uuid_of(r.get(0)?), uuid_of(r.get(1)?), r.get(2)?, r.get(3)?)))?
            .collect::<std::result::Result<_, _>>()?;

        let mut fathers: HashMap<Uuid, usize> = HashMap::new();
        let mut mothers: HashMap<Uuid, usize> = HashMap::new();
        for (a, b, kind, date) in &rels {
            let (Some(pa), Some(pb)) = (people.get(a), people.get(b)) else { continue };
            if a == b {
                push(pa, "self_relation", "error", vec![]);
                continue;
            }
            match kind.as_str() {
                "ParentChild" => {
                    let (parent, child) = (pa, pb);
                    match parent.gender.as_str() {
                        "Male" => *fathers.entry(child.id).or_default() += 1,
                        "Female" => *mothers.entry(child.id).or_default() += 1,
                        _ => {}
                    }
                    if let (Some(pb_y), Some(cb_y)) = (parent.birth, child.birth) {
                        if cb_y < pb_y {
                            push(child, "child_older_than_parent", "error", vec![parent.name.clone(), y(cb_y), y(pb_y)]);
                        } else {
                            let age = cb_y - pb_y;
                            if age < MIN_PARENT_AGE {
                                push(child, "parent_too_young", "warning", vec![parent.name.clone(), y(age)]);
                            }
                            if parent.gender == "Female" && age > MAX_MOTHER_AGE {
                                push(child, "mother_too_old", "warning", vec![parent.name.clone(), y(age)]);
                            }
                        }
                    }
                    if let (Some(pd), Some(cb)) = (parent.death, child.birth) {
                        // Ojciec może zmarć na krótko przed narodzinami dziecka (do roku); matka nie.
                        let slack = if parent.gender == "Male" { 1 } else { 0 };
                        if cb > pd + slack {
                            push(child, "born_after_parent_death", "error", vec![parent.name.clone(), y(cb), y(pd)]);
                        }
                    }
                }
                "Spouse" => {
                    if let Some(my) = extract_year(date) {
                        for p in [pa, pb] {
                            let other = if p.id == pa.id { pb } else { pa };
                            if let Some(b) = p.birth {
                                if my < b {
                                    push(p, "marriage_before_birth", "error", vec![other.name.clone(), y(my), y(b)]);
                                } else if my - b < MIN_MARRIAGE_AGE {
                                    push(p, "marriage_too_young", "warning", vec![other.name.clone(), y(my - b)]);
                                }
                            }
                            if let Some(d) = p.death {
                                if my > d {
                                    push(p, "marriage_after_death", "error", vec![other.name.clone(), y(my), y(d)]);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        for (child, n) in fathers.iter().filter(|(_, n)| **n > 1) {
            if let Some(p) = people.get(child) {
                push(p, "two_fathers", "warning", vec![n.to_string()]);
            }
        }
        for (child, n) in mothers.iter().filter(|(_, n)| **n > 1) {
            if let Some(p) = people.get(child) {
                push(p, "two_mothers", "warning", vec![n.to_string()]);
            }
        }

        let rank = |s: &str| match s {
            "error" => 0,
            "warning" => 1,
            _ => 2,
        };
        issues.sort_by(|a, b| {
            rank(a.severity).cmp(&rank(b.severity)).then_with(|| a.person_name.cmp(&b.person_name)).then_with(|| a.code.cmp(b.code))
        });
        Ok(issues)
    }
}
