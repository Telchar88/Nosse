// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Our own GEDCOM 5.5.1 parser (line by line). Deliberately without an external library:
//! in the earlier C# version the GeneGenie library turned out to be unreliable.

use crate::model::{ImportSource, ImportedFamily, ImportedPerson, ImportedResidence};
use crate::places::split_place;

/// Turns file bytes into text: a UTF-8/UTF-16 BOM, then UTF-8, as a last resort Windows-1250
/// (old programs write "ANSI"). Also returns the name of the encoding used, for warnings.
pub fn decode_text(bytes: &[u8]) -> (String, &'static str) {
    if let Some((enc, _)) = encoding_rs::Encoding::for_bom(bytes) {
        let (t, _) = enc.decode_with_bom_removal(bytes);
        return (t.into_owned(), enc.name());
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_string(), "UTF-8"),
        Err(_) => (encoding_rs::WINDOWS_1250.decode(bytes).0.into_owned(), "windows-1250"),
    }
}

#[derive(Debug, Default)]
struct Node {
    tag: String,
    value: String,
    xref: String,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, tag: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.tag == tag)
    }
    fn children_of<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |c| c.tag == tag)
    }
    fn value_of(&self, tag: &str) -> String {
        self.child(tag).map(|c| c.value.trim().to_string()).unwrap_or_default()
    }
    fn path_value(&self, path: &[&str]) -> String {
        let mut n = self;
        for t in path {
            match n.child(t) {
                Some(c) => n = c,
                None => return String::new(),
            }
        }
        n.value.trim().to_string()
    }
}

fn strip_at(s: &str) -> String {
    s.trim().trim_matches('@').to_string()
}

/// Turns text into a tree of level-0 records. Handles CONC/CONT, CRLF/LF/CR and a BOM.
fn build_tree(text: &str, warnings: &mut Vec<String>) -> Vec<Node> {
    let text = text.trim_start_matches('\u{feff}');
    let mut roots: Vec<Node> = Vec::new();
    // path stack: child indexes from the root; depth = level
    let mut path: Vec<usize> = Vec::new();
    let mut last_level: Option<u32> = None;

    for (no, raw) in text.replace("\r\n", "\n").replace('\r', "\n").split('\n').enumerate() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        let mut it = trimmed.splitn(2, ' ');
        let level: u32 = match it.next().and_then(|l| l.parse().ok()) {
            Some(l) => l,
            None => {
                warnings.push(format!("Linia {}: nie zaczyna się od numeru poziomu, pominięta.", no + 1));
                continue;
            }
        };
        let rest = it.next().unwrap_or("").trim_start();
        let (xref, rest) = if rest.starts_with('@') {
            match rest.split_once(' ') {
                Some((x, r)) => (strip_at(x), r.trim_start()),
                None => (strip_at(rest), ""),
            }
        } else {
            (String::new(), rest)
        };
        let (tag, value) = match rest.split_once(' ') {
            Some((t, v)) => (t.to_string(), v.to_string()),
            None => (rest.to_string(), String::new()),
        };

        if tag == "CONC" || tag == "CONT" {
            if let Some(n) = node_at_mut(&mut roots, &path) {
                if tag == "CONT" {
                    n.value.push('\n');
                }
                n.value.push_str(&value);
            }
            continue;
        }

        let depth = level as usize;
        if depth > path.len() || (last_level.is_none() && level != 0) {
            warnings.push(format!("Linia {}: poziom {level} bez rodzica, pominięta.", no + 1));
            continue;
        }
        path.truncate(depth);
        let node = Node { tag, value, xref, children: Vec::new() };
        if depth == 0 {
            roots.push(node);
            path.push(roots.len() - 1);
        } else {
            let parent = node_at_mut(&mut roots, &path).expect("ścieżka wskazuje istniejący węzeł");
            parent.children.push(node);
            let idx = parent.children.len() - 1;
            path.push(idx);
        }
        last_level = Some(level);
    }
    roots
}

fn node_at_mut<'a>(roots: &'a mut [Node], path: &[usize]) -> Option<&'a mut Node> {
    let (first, rest) = path.split_first()?;
    let mut n = roots.get_mut(*first)?;
    for i in rest {
        n = n.children.get_mut(*i)?;
    }
    Some(n)
}

// ---------- daty ----------

const MONTHS_EN: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
const MONTHS_PL: [&str; 12] =
    ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"];

/// A single date without qualifiers: "22 FEB 1968", "FEB 1968", "1809", "11.11.1966r.".
fn format_single(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    // Polish dotted notation: d.m.yyyy, also with a trailing "r."
    if s.contains('.') {
        let cleaned = s.trim_end_matches(|c: char| !c.is_ascii_digit());
        let nums: Vec<&str> = cleaned.split('.').map(str::trim).collect();
        if nums.len() == 3 && nums.iter().all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) {
            let (d, m, y) = (nums[0].parse::<u32>().ok()?, nums[1].parse::<usize>().ok()?, nums[2]);
            if (1..=31).contains(&d) && (1..=12).contains(&m) && y.len() == 4 {
                return Some(format!("{d} {} {y}", MONTHS_PL[m - 1]));
            }
        }
    }
    let tokens: Vec<&str> = s.split_whitespace().collect();
    let month_of = |t: &str| MONTHS_EN.iter().position(|m| t.to_uppercase().starts_with(m) && t.len() <= 9).filter(|_| t.len() >= 3);
    let is_year = |t: &str| {
        t.chars().take(4).all(|c| c.is_ascii_digit())
            && t.len() >= 3
            && t.len() <= 9
            && t.chars().next().is_some_and(|c| c.is_ascii_digit())
    };
    match tokens.as_slice() {
        [y] if is_year(y) => Some((*y).to_string()),
        [m, y] if month_of(m).is_some() && is_year(y) => Some(format!("{} {y}", MONTHS_PL[month_of(m)?])),
        [d, m, y] if d.chars().all(|c| c.is_ascii_digit()) && month_of(m).is_some() && is_year(y) => {
            Some(format!("{} {} {y}", d.parse::<u32>().ok()?, MONTHS_PL[month_of(m)?]))
        }
        _ => None,
    }
}

/// Formats a GEDCOM date in Polish: "ABT 1918" -> "ok. 1918", "BET 1734 AND 1793" -> "między 1734 a 1793".
/// Notations it does not understand are returned unchanged (nothing is lost).
pub fn format_date(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    let up = s.to_uppercase();
    let tail = |prefix: &str| s[prefix.len()..].trim().to_string();
    let single = |t: &str| format_single(t).unwrap_or_else(|| t.trim().to_string());

    for (kw, pl) in [("ABT", "ok."), ("ABOUT", "ok."), ("CAL", "ok."), ("EST", "ok."), ("BEF", "przed"), ("AFT", "po")] {
        if up.starts_with(kw) && up[kw.len()..].starts_with([' ', '.']) {
            let rest = s[kw.len()..].trim_start_matches('.').trim();
            return format!("{pl} {}", single(rest));
        }
    }
    if up.starts_with("BET ") {
        let body = tail("BET ");
        if let Some(pos) = body.to_uppercase().find(" AND ") {
            return format!("między {} a {}", single(&body[..pos]), single(&body[pos + 5..]));
        }
    }
    if up.starts_with("FROM ") {
        let body = tail("FROM ");
        if let Some(pos) = body.to_uppercase().find(" TO ") {
            return format!("od {} do {}", single(&body[..pos]), single(&body[pos + 4..]));
        }
        return format!("od {}", single(&body));
    }
    if up.starts_with("TO ") {
        return format!("do {}", single(&tail("TO ")));
    }
    single(s)
}

// ---------- people and families ----------

#[derive(Debug, PartialEq)]
struct Surnames {
    last: String,
    maiden: String,
    /// Whether to keep the "Nazwisko po mężu: …" line in the notes.
    keep_married_note: bool,
}

/// The single source of truth about surnames. MyHeritage puts the MAIDEN name in `NAME`
/// and the married name separately in `_MARNM`. We swap only in unambiguous cases:
/// a woman, `_MARNM` non-empty and DIFFERENT from the surname (a literal comparison, case-sensitive and
/// with Polish characters), without `/` and `(` (we cannot tell a spelling variant from a second marriage).
/// In doubtful cases we change nothing, and the information stays in the notes.
fn resolve_surnames(surname: &str, married: &str, female: bool) -> Surnames {
    let married = married.trim();
    let unambiguous = female && !married.is_empty() && married != surname && !married.contains('/') && !married.contains('(');
    if unambiguous {
        Surnames { last: married.to_string(), maiden: surname.to_string(), keep_married_note: false }
    } else {
        Surnames { last: surname.to_string(), maiden: String::new(), keep_married_note: !married.is_empty() && married != surname }
    }
}

/// "First /Surname/ suffix" -> (first name, surname).
fn split_name(value: &str) -> (String, String) {
    match (value.find('/'), value.rfind('/')) {
        (Some(a), Some(b)) if b > a => {
            let given = format!("{} {}", value[..a].trim(), value[b + 1..].trim());
            (given.trim().to_string(), value[a + 1..b].trim().to_string())
        }
        _ => (value.trim().to_string(), String::new()),
    }
}

fn address_of(n: &Node) -> (String, String, String) {
    // (street, city, country) from `ADDR` and its subordinate ADR1/CITY/CTRY; the ADDR value itself is the street
    let mut street = n.value.lines().next().unwrap_or("").trim().to_string();
    if street.is_empty() {
        street = n.value_of("ADR1");
    }
    (street, n.value_of("CITY"), n.value_of("CTRY"))
}

fn person_from(node: &Node, warnings: &mut Vec<String>) -> ImportedPerson {
    let id = node.xref.clone();
    let name_node = node.child("NAME");
    let (mut first, mut surname) = name_node.map(|n| split_name(&n.value)).unwrap_or_default();
    if let Some(n) = name_node {
        if first.is_empty() {
            first = n.value_of("GIVN");
        }
        if surname.is_empty() {
            surname = n.value_of("SURN");
        }
    }
    let mut married = name_node.map(|n| n.value_of("_MARNM")).unwrap_or_default();
    if married.is_empty() {
        married = node.value_of("_MARNM");
    }
    let gender = match node.value_of("SEX").to_uppercase().as_str() {
        "M" => Some(true),
        "F" => Some(false),
        _ => None,
    };
    let sn = resolve_surnames(&surname, &married, gender == Some(false));

    let mut p = ImportedPerson {
        source_id: id.clone(),
        first_name: first,
        last_name: sn.last,
        maiden_name: sn.maiden,
        gender,
        ..Default::default()
    };
    if sn.keep_married_note {
        p.notes.push(format!("Nazwisko po mężu: {married}"));
    }

    p.birth_date = format_date(&node.path_value(&["BIRT", "DATE"]));
    let (c, r, k) = split_place(&node.path_value(&["BIRT", "PLAC"]));
    (p.birth_place, p.birth_voivodeship, p.birth_country) = (c, r, k);
    p.death_date = format_date(&node.path_value(&["DEAT", "DATE"]));
    let (c, r, k) = split_place(&node.path_value(&["DEAT", "PLAC"]));
    (p.death_place, p.death_voivodeship, p.death_country) = (c, r, k);

    p.cemetery = node.path_value(&["BURI", "PLAC"]);
    p.occupation = node.value_of("OCCU");

    for resi in node.children_of("RESI") {
        let (street, city_a, country_a) = resi.child("ADDR").map(address_of).unwrap_or_default();
        let (city_p, region, country_p) = split_place(&resi.value_of("PLAC"));
        let r = ImportedResidence {
            street,
            city: if city_p.is_empty() { city_a } else { city_p },
            region,
            country: if country_p.is_empty() { country_a } else { country_p },
            date: format_date(&resi.value_of("DATE")),
            reason: "Unknown".into(),
        };
        if r.street.is_empty() && r.city.is_empty() {
            continue;
        }
        p.residences.push(r);
    }
    p.add_birth_residence();
    for note in node.children_of("NOTE") {
        let t = note.value.trim();
        if !t.is_empty() && !t.starts_with('@') {
            p.notes.push(t.to_string());
        }
    }
    if !p.is_usable() {
        warnings.push(format!("Osoba {id}: brak imienia i nazwiska, pominięta."));
    }
    p
}

/// Reads GEDCOM text. People without a first and last name are skipped with a warning.
pub fn parse_gedcom(text: &str) -> ImportSource {
    let mut src = ImportSource::default();
    for node in build_tree(text, &mut src.warnings) {
        match node.tag.as_str() {
            "INDI" => {
                let p = person_from(&node, &mut src.warnings);
                if p.is_usable() {
                    src.persons.push(p);
                }
            }
            "FAM" => {
                let ptr = |t: &str| Some(strip_at(&node.value_of(t))).filter(|s| !s.is_empty());
                src.families.push(ImportedFamily {
                    husband: ptr("HUSB"),
                    wife: ptr("WIFE"),
                    children: node.children_of("CHIL").map(|c| strip_at(&c.value)).filter(|s| !s.is_empty()).collect(),
                    marriage_date: format_date(&node.path_value(&["MARR", "DATE"])),
                    marriage_place: node.path_value(&["MARR", "PLAC"]),
                });
            }
            _ => {}
        }
    }
    src
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cztery_formaty_dat() {
        assert_eq!(format_date("22 FEB 1968"), "22 lutego 1968");
        assert_eq!(format_date("FEB 1968"), "lutego 1968");
        assert_eq!(format_date("ABT 1918"), "ok. 1918");
        assert_eq!(format_date("BEF 1844"), "przed 1844");
        assert_eq!(format_date("AFT 1900"), "po 1900");
        assert_eq!(format_date("BET 1734 AND 1793"), "między 1734 a 1793");
        assert_eq!(format_date("1809"), "1809");
        assert_eq!(format_date("11.11.1966r."), "11 listopada 1966");
        assert_eq!(format_date("1.5.1900"), "1 maja 1900");
        assert_eq!(format_date("FROM 1900 TO 1910"), "od 1900 do 1910");
        assert_eq!(format_date("ABT 3 MAR 1900"), "ok. 3 marca 1900");
        assert_eq!(format_date("  "), "");
        // what is not understood stays unchanged
        assert_eq!(format_date("wiosną 1900"), "wiosną 1900");
        assert_eq!(format_date("ok. 1918"), "ok. 1918");
    }

    #[test]
    fn nazwiska_regula_jednoznaczna() {
        // a woman, a different _MARNM: the married name becomes the surname, the maiden name comes from NAME
        assert_eq!(
            resolve_surnames("Śliwa", "Nowak", true),
            Surnames { last: "Nowak".into(), maiden: "Śliwa".into(), keep_married_note: false }
        );
        // a man: unchanged, but a note
        assert_eq!(resolve_surnames("Kos", "Inny", false), Surnames { last: "Kos".into(), maiden: "".into(), keep_married_note: true });
        // doubtful (slash, parenthesis): unchanged + a note
        assert!(resolve_surnames("Śliwa", "Nowak/Kot", true).keep_married_note);
        assert!(resolve_surnames("Śliwa", "Nowak (2.)", true).keep_married_note);
        // the same surname differing only in case is a DIFFERENT surname (a literal comparison)
        assert_eq!(resolve_surnames("Nowak", "NOWAK", true).last, "NOWAK");
        // identical: nothing to do
        assert_eq!(
            resolve_surnames("Nowak", "Nowak", true),
            Surnames { last: "Nowak".into(), maiden: "".into(), keep_married_note: false }
        );
        assert!(!resolve_surnames("Nowak", "", true).keep_married_note);
    }

    #[test]
    fn imie_i_nazwisko_z_ukosnikow() {
        assert_eq!(split_name("Józef Antoni /Wróblewski/"), ("Józef Antoni".into(), "Wróblewski".into()));
        assert_eq!(split_name("Jan /Kowalski/ Jr."), ("Jan Jr.".into(), "Kowalski".into()));
        assert_eq!(split_name("Bez nazwiska"), ("Bez nazwiska".into(), "".into()));
    }

    #[test]
    fn conc_cont_bom_i_crlf() {
        let t = "\u{feff}0 HEAD\r\n1 CHAR UTF-8\r\n0 @I1@ INDI\r\n1 NAME Jan /Nowak/\r\n1 NOTE Pierwsza linia\r\n2 CONT druga\r\n2 CONC  ciąg dalszy\r\n0 TRLR\r\n";
        let s = parse_gedcom(t);
        assert_eq!(s.persons.len(), 1);
        assert_eq!(s.persons[0].notes, vec!["Pierwsza linia\ndruga ciąg dalszy".to_string()]);
        assert_eq!(s.persons[0].source_id, "I1");
    }

    #[test]
    fn osoba_bez_nazwy_pominieta() {
        let s = parse_gedcom("0 @I1@ INDI\n1 SEX M\n0 @I2@ INDI\n1 NAME /Kos/\n");
        assert_eq!(s.persons.len(), 1);
        assert_eq!(s.persons[0].last_name, "Kos");
        assert!(!s.warnings.is_empty());
    }

    #[test]
    fn kodowanie_1250() {
        let (t, enc) = decode_text(&[0x4a, 0xf3, 0x7a, 0x65, 0x66]); // "Józef" in Windows-1250
        assert_eq!((t.as_str(), enc), ("Józef", "windows-1250"));
        assert_eq!(decode_text("Łódź".as_bytes()).1, "UTF-8");
    }
}
