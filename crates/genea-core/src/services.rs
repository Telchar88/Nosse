// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Online services for searching for a person: editable URL templates.
//!
//! A template contains fields in braces, substituted by `build_url`. The default list is versioned
//! (`DEFAULTS_VERSION`): when the version is bumped, `merge_new_defaults` adds missing services and fixes
//! untouched templates, leaving the user's changes alone and not restoring services the user removed.

use serde::{Deserialize, Serialize};

pub const CATEGORY_SEARCH: &str = "search";
pub const CATEGORY_GRAVE: &str = "grave";

/// Bump by 1 when you add services to `defaults()` or fix a default template (also add to `TEMPLATE_MIGRATIONS`).
pub const DEFAULTS_VERSION: u32 = 5;

/// The Geneteka code used when the voivodeship is unknown (Lesser Poland).
pub const DEFAULT_GENETEKA_CODE: &str = "06mp";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchService {
    pub name: String,
    pub url_template: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// "search" (general person search) or "grave" (grave search engines).
    #[serde(default = "search_cat")]
    pub category: String,
}

fn yes() -> bool {
    true
}
fn search_cat() -> String {
    CATEGORY_SEARCH.to_string()
}

fn svc(category: &str, name: &str, url: &str) -> SearchService {
    SearchService { name: name.into(), url_template: url.into(), enabled: true, category: category.into() }
}

/// Voivodeships with Geneteka codes (the `w` parameter). Former Second Republic voivodeships in the Borderlands are mapped to the nearest region
/// available in Geneteka: Ukraine (21uk), Belarus (22br), Lithuania (23lt). The codes were verified on 2026-07-19.
pub const VOIVODESHIPS: [(&str, &str); 23] = [
    ("dolnośląskie", "01ds"),
    ("kujawsko-pomorskie", "02kp"),
    ("lubelskie", "03lb"),
    ("lubuskie", "04ls"),
    ("łódzkie", "05ld"),
    ("małopolskie", "06mp"),
    ("mazowieckie", "07mz"),
    ("opolskie", "08op"),
    ("podkarpackie", "09pk"),
    ("podlaskie", "10pl"),
    ("pomorskie", "11pm"),
    ("śląskie", "12sl"),
    ("świętokrzyskie", "13sk"),
    ("warmińsko-mazurskie", "14wm"),
    ("wielkopolskie", "15wp"),
    ("zachodniopomorskie", "16zp"),
    ("lwowskie", "21uk"),
    ("stanisławowskie", "21uk"),
    ("tarnopolskie", "21uk"),
    ("wołyńskie", "21uk"),
    ("poleskie", "22br"),
    ("nowogródzkie", "22br"),
    ("wileńskie", "23lt"),
];

/// The Geneteka code for a voivodeship name (exact, case-insensitive); None when unknown.
pub fn geneteka_code(voivodeship: &str) -> Option<&'static str> {
    let v = voivodeship.trim().to_lowercase();
    VOIVODESHIPS.iter().find(|(n, _)| *n == v).map(|(_, c)| *c)
}

/// The data for searching for a person.
#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub first_name: String,
    pub last_name: String,
    pub locality: String,
    pub voivodeship_name: String,
    pub geneteka_code: Option<String>,
    pub country: String,
}

/// Wbudowane serwisy (wzorce zweryfikowane w wersji C#, 2026-07-19).
pub fn defaults() -> Vec<SearchService> {
    use CATEGORY_GRAVE as G;
    use CATEGORY_SEARCH as S;
    vec![
        svc(S, "Geneteka", "https://geneteka.genealodzy.pl/index.php?op=gt&lang=pol&w={wg}&search_lastname={nazwisko}&search_name={imie}"),
        svc(S, "FamilySearch", "https://www.familysearch.org/search/record/results?q.givenName={imie}&q.surname={nazwisko}"),
        svc(S, "MyHeritage", "https://www.myheritage.pl/names/{imie_slug}_{nazwisko_slug}"),
        svc(S, "Geni", "https://www.geni.com/search?search_type=people&names={imie_nazwisko}"),
        svc(S, "Find A Grave", "https://www.findagrave.com/memorial/search?firstname={imie}&lastname={nazwisko}"),
        svc(S, "Szukaj w Archiwach", "https://www.szukajwarchiwach.gov.pl/wyszukiwarka?p_p_id=Result&p_p_lifecycle=1&p_p_state=normal&p_p_mode=view&_Result_javax.portlet.action=szukajZFiltramiBezJs&_Result_keywords={imie_nazwisko}%20{miejscowosc}"),
        svc(S, "Google (ogólnie)", "https://www.google.com/search?q=%22{imie_nazwisko}%22+genealogia"),
        svc(S, "Poznan Project (PL, Wielkopolska)", "https://poznan-project.psnc.pl/index.php?lastname={nazwisko}&lang=pl"),
        svc(S, "GEDBAS (DE)", "https://gedbas.genealogy.net/search/simple?lastname={nazwisko}&firstname={imie}&placename=&timelimit=none"),
        svc(S, "genealogy.net – metasearch (DE)", "https://meta.genealogy.net/search?lastname={nazwisko}&placename="),
        svc(S, "ANNO – gazety (AT)", "https://anno.onb.ac.at/anno-suche/simple?query={imie_nazwisko}"),
        svc(S, "epaveldas.lt (LT)", "https://www.epaveldas.lt/search?term={nazwisko}"),
        svc(S, "Rodovid (UA)", "https://uk.rodovid.org/wk/Special:Search?search={imie_nazwisko}"),
        svc(S, "Ancestry", "https://www.ancestry.com/search?name={imie}_{nazwisko}"),
        svc(G, "Find A Grave", "https://www.findagrave.com/memorial/search?firstname={imie}&lastname={nazwisko}"),
        svc(G, "BillionGraves", "https://billiongraves.com/search/results?given_names={imie}&family_names={nazwisko}"),
        svc(G, "Google – grób", "https://www.google.com/search?q=%22{imie_nazwisko}%22+gr%C3%B3b+cmentarz+{miejscowosc}"),
    ]
}

/// (Name, OLD default template, NEW template): we update only entries with exactly the old template.
const TEMPLATE_MIGRATIONS: &[(&str, &str, &str)] = &[
    (
        "FamilySearch",
        "https://www.familysearch.org/search/record/results?q.givenName={imie}&q.surname={nazwisko}&q.birthLikePlace={miejsce}",
        "https://www.familysearch.org/search/record/results?q.givenName={imie}&q.surname={nazwisko}",
    ),
    (
        "GEDBAS (DE)",
        "https://gedbas.genealogy.net/search/simple?lastname={nazwisko}&firstname={imie}&placename={miejscowosc}&timelimit=none",
        "https://gedbas.genealogy.net/search/simple?lastname={nazwisko}&firstname={imie}&placename=&timelimit=none",
    ),
    (
        "genealogy.net – metasearch (DE)",
        "https://meta.genealogy.net/search?lastname={nazwisko}&placename={miejscowosc}",
        "https://meta.genealogy.net/search?lastname={nazwisko}&placename=",
    ),
    (
        "Google (ogólnie)",
        "https://www.google.com/search?q=%22{imie_nazwisko}%22+{miejscowosc}+genealogia",
        "https://www.google.com/search?q=%22{imie_nazwisko}%22+genealogia",
    ),
];

/// Adds new default services and fixes untouched templates, but only when `seeded_version` < `DEFAULTS_VERSION`
/// (otherwise services the user removed would come back on every start). Returns `true` when the list changed.
/// The comparison key: (name OR template) within a category, so a service the user renamed
/// does not come back as a duplicate, and "Find A Grave" may exist in both categories.
pub fn merge_new_defaults(list: &mut Vec<SearchService>, seeded_version: u32) -> bool {
    if seeded_version >= DEFAULTS_VERSION {
        return false;
    }
    let mut changed = false;
    for (name, old, new) in TEMPLATE_MIGRATIONS {
        for s in list.iter_mut() {
            if s.name == *name && s.url_template == *old {
                s.url_template = (*new).to_string();
                changed = true;
            }
        }
    }
    for d in defaults() {
        let exists = list.iter().any(|s| s.category == d.category && (s.name == d.name || s.url_template == d.url_template));
        if !exists {
            list.push(d);
            changed = true;
        }
    }
    changed
}

/// The equivalent of `Uri.EscapeDataString`: keeps letters, digits and `-._~`, turns the rest (UTF-8 bytes) into %XX.
pub fn escape_data(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.trim().bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Builds an address from a template. Fields: {imie} {nazwisko} {imie_nazwisko} {miejscowosc} {wojewodztwo} {kraj}
/// {miejsce} (locality + voivodeship) {wg} (the Geneteka code) {imie_slug} {nazwisko_slug}.
pub fn build_url(template: &str, q: &SearchQuery) -> String {
    if template.trim().is_empty() {
        return String::new();
    }
    let first = q.first_name.trim();
    let last = q.last_name.trim();
    let full_name = format!("{first} {last}").trim().to_string();
    let place = [q.locality.trim(), q.voivodeship_name.trim()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
    let slug = |s: &str| s.to_lowercase().replace(' ', "_");
    let wg = q.geneteka_code.as_deref().filter(|c| !c.trim().is_empty()).unwrap_or(DEFAULT_GENETEKA_CODE);
    // Composite fields first (longer names), then the simple ones.
    template
        .replace("{imie_nazwisko}", &escape_data(&full_name))
        .replace("{imie_slug}", &escape_data(&slug(first)))
        .replace("{nazwisko_slug}", &escape_data(&slug(last)))
        .replace("{miejscowosc}", &escape_data(&q.locality))
        .replace("{wojewodztwo}", &escape_data(&q.voivodeship_name))
        .replace("{miejsce}", &escape_data(&place))
        .replace("{kraj}", &escape_data(&q.country))
        .replace("{imie}", &escape_data(first))
        .replace("{nazwisko}", &escape_data(last))
        .replace("{wg}", wg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q() -> SearchQuery {
        SearchQuery {
            first_name: "Jan Maria".into(),
            last_name: "Wróblewski".into(),
            locality: "Lipnica".into(),
            voivodeship_name: "małopolskie".into(),
            geneteka_code: None,
            country: "Polska".into(),
        }
    }

    #[test]
    fn kodowanie_jak_uri_escape_data_string() {
        assert_eq!(escape_data("Wróblewski"), "Wr%C3%B3blewski");
        assert_eq!(escape_data(" a b/c~d "), "a%20b%2Fc~d");
    }

    #[test]
    fn budowanie_adresu_z_szablonu() {
        let g = build_url("https://geneteka.genealodzy.pl/index.php?w={wg}&search_lastname={nazwisko}&search_name={imie}", &q());
        assert_eq!(g, "https://geneteka.genealodzy.pl/index.php?w=06mp&search_lastname=Wr%C3%B3blewski&search_name=Jan%20Maria");
        let mut with_code = q();
        with_code.geneteka_code = Some("12sl".into());
        assert!(build_url("{wg}", &with_code) == "12sl");
        assert_eq!(build_url("https://x/{imie_slug}_{nazwisko_slug}", &q()), "https://x/jan_maria_wr%C3%B3blewski");
        assert_eq!(build_url("{imie_nazwisko}|{miejsce}", &q()), "Jan%20Maria%20Wr%C3%B3blewski|Lipnica%20ma%C5%82opolskie");
        assert_eq!(build_url("  ", &q()), "");
    }

    #[test]
    fn kody_geneteki_wojewodztw() {
        assert_eq!(geneteka_code("małopolskie"), Some("06mp"));
        assert_eq!(geneteka_code("  Śląskie "), Some("12sl"));
        assert_eq!(geneteka_code("lwowskie"), Some("21uk"));
        assert_eq!(geneteka_code("Bawaria"), None);
        assert_eq!(geneteka_code(""), None);
    }

    #[test]
    fn domyslne_maja_obie_kategorie_i_unikatowe_klucze() {
        let d = defaults();
        assert_eq!(d.iter().filter(|s| s.category == CATEGORY_GRAVE).count(), 3);
        for (i, a) in d.iter().enumerate() {
            for b in &d[i + 1..] {
                assert!(!(a.category == b.category && (a.name == b.name || a.url_template == b.url_template)), "duplikat: {}", a.name);
            }
        }
    }

    #[test]
    fn dokladanie_domyslnych_tylko_raz_i_bez_przywracania_usunietych() {
        // The user has only Geneteka (general) and "Find A Grave" in the general category; they removed the rest.
        let mut list = vec![defaults()[0].clone(), defaults()[4].clone()];
        assert!(merge_new_defaults(&mut list, 4));
        assert!(list.iter().any(|s| s.name == "Find A Grave" && s.category == CATEGORY_GRAVE)); // the grave variant added
        let n = list.len();
        assert!(!merge_new_defaults(&mut list, DEFAULTS_VERSION)); // current version: does nothing
        list.retain(|s| s.name != "Ancestry");
        assert!(!merge_new_defaults(&mut list, DEFAULTS_VERSION));
        assert!(list.len() < n);
    }

    #[test]
    fn przemianowany_serwis_nie_wraca_jako_duplikat_a_edytowany_szablon_zostaje() {
        let mut list = defaults();
        list.iter_mut().find(|s| s.name == "Geni").unwrap().name = "Moje Geni".into();
        list.iter_mut().find(|s| s.name == "FamilySearch").unwrap().url_template = "https://moje/{imie}".into();
        let before = list.len();
        merge_new_defaults(&mut list, 1);
        assert_eq!(list.len(), before); // "My Geni" has the same template → no second Geni added
        assert_eq!(list.iter().find(|s| s.name == "FamilySearch").unwrap().url_template, "https://moje/{imie}");
    }

    #[test]
    fn migracja_starego_szablonu_tylko_gdy_nietkniety() {
        let mut list = vec![svc(CATEGORY_SEARCH, "Google (ogólnie)", TEMPLATE_MIGRATIONS[3].1)];
        assert!(merge_new_defaults(&mut list, 2));
        assert_eq!(list[0].url_template, TEMPLATE_MIGRATIONS[3].2);
    }
}
