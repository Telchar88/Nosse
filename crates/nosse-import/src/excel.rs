// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Import from Excel (.xlsx) and a template to fill in.

use std::path::Path;

use calamine::{open_workbook_auto, Data, Reader};
use rust_xlsxwriter::{Format, Workbook};

use crate::model::{ImportError, ImportSource, ImportedPerson};

/// Template columns: (key, header, width, hint).
const COLUMNS: [(&str, &str, f64, &str); 15] = [
    ("last", "Nazwisko", 18.0, "nazwisko (u kobiet: aktualne, po mężu)"),
    ("first", "Imię", 18.0, "imię lub imiona"),
    ("maiden", "Nazwisko panieńskie", 20.0, "tylko jeśli inne niż nazwisko"),
    ("gender", "Płeć", 8.0, "M lub K"),
    ("birth_date", "Data urodzenia", 18.0, "dowolny zapis: 22 lutego 1968, ok. 1918, 1890?"),
    ("birth_place", "Miejsce urodzenia", 20.0, "miejscowość"),
    ("birth_country", "Kraj urodzenia", 16.0, ""),
    ("birth_voiv", "Województwo urodzenia", 22.0, ""),
    ("death_date", "Data śmierci", 18.0, "puste, jeśli osoba żyje lub data nieznana"),
    ("death_place", "Miejsce śmierci", 20.0, ""),
    ("death_country", "Kraj śmierci", 16.0, ""),
    ("death_voiv", "Województwo śmierci", 22.0, ""),
    ("cemetery", "Cmentarz", 20.0, "miejsce pochówku"),
    ("occupation", "Zawód", 18.0, ""),
    ("notes", "Notatki", 40.0, ""),
];

/// Turns a header into a key: lowercase, without Polish characters and non-alphanumeric characters.
fn header_key(h: &str) -> String {
    let flat: String = h
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            c => c,
        })
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    match flat.as_str() {
        "nazwisko" | "lastname" | "surname" => "last",
        "imie" | "imiona" | "firstname" | "givenname" => "first",
        "nazwiskopanienskie" | "panienskie" | "maidenname" => "maiden",
        "plec" | "gender" | "sex" => "gender",
        "dataurodzenia" | "urodzenie" | "dataur" | "birthdate" => "birth_date",
        "miejsceurodzenia" | "miejsceur" | "birthplace" => "birth_place",
        "krajurodzenia" => "birth_country",
        "wojewodztwourodzenia" => "birth_voiv",
        "datasmierci" | "datazgonu" | "zgon" | "deathdate" => "death_date",
        "miejscesmierci" | "miejscezgonu" | "deathplace" => "death_place",
        "krajsmierci" => "death_country",
        "wojewodztwosmierci" => "death_voiv",
        "cmentarz" | "pochowek" | "miejscepochowku" => "cemetery",
        "zawod" | "occupation" => "occupation",
        "notatki" | "uwagi" | "notes" => "notes",
        _ => "",
    }
    .to_string()
}

/// Days since 1970-01-01 -> (year, month, day); the Gregorian calendar algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

const MONTHS_PL: [&str; 12] =
    ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"];

fn polish_date(y: i64, m: u32, d: u32) -> String {
    format!("{d} {} {y}", MONTHS_PL[(m - 1) as usize])
}

/// Cell -> text. Excel dates (numbers with a date format) are turned into "22 lutego 1968".
pub(crate) fn cell_text(c: &Data) -> String {
    match c {
        Data::Empty => String::new(),
        Data::String(s) => s.trim().to_string(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 {
                format!("{}", *f as i64)
            } else {
                f.to_string()
            }
        }
        Data::Bool(b) => if *b { "tak" } else { "nie" }.to_string(),
        Data::DateTime(dt) => {
            let serial = dt.as_f64();
            if dt.is_datetime() && serial >= 1.0 {
                let (y, m, d) = civil_from_days(serial.floor() as i64 - 25_569);
                polish_date(y, m, d)
            } else {
                String::new()
            }
        }
        Data::DateTimeIso(s) => {
            let day = s.split('T').next().unwrap_or("");
            let p: Vec<&str> = day.split('-').collect();
            match (
                p.first().and_then(|v| v.parse::<i64>().ok()),
                p.get(1).and_then(|v| v.parse::<u32>().ok()),
                p.get(2).and_then(|v| v.parse::<u32>().ok()),
            ) {
                (Some(y), Some(m), Some(d)) if (1..=12).contains(&m) => polish_date(y, m, d),
                _ => s.clone(),
            }
        }
        other => other.to_string(),
    }
}

fn parse_gender(s: &str) -> Option<bool> {
    match s.trim().to_lowercase().as_str() {
        "m" | "mężczyzna" | "mezczyzna" | "male" | "chłopiec" => Some(true),
        "k" | "kobieta" | "f" | "female" | "ż" | "z" | "dziewczynka" => Some(false),
        _ => None,
    }
}

/// Reads the first sheet (or "Osoby") and returns people for the preview.
pub fn read_xlsx(path: &Path) -> Result<ImportSource, ImportError> {
    let mut wb = open_workbook_auto(path).map_err(|e| ImportError::Invalid(format!("Nie można otworzyć pliku Excel: {e}")))?;
    let names = wb.sheet_names();
    let sheet = names
        .iter()
        .find(|n| n.eq_ignore_ascii_case("Osoby"))
        .or(names.first())
        .cloned()
        .ok_or_else(|| ImportError::Invalid("Plik nie ma żadnego arkusza.".into()))?;
    let range = wb.worksheet_range(&sheet).map_err(|e| ImportError::Invalid(format!("Nie można odczytać arkusza „{sheet}”: {e}")))?;

    let mut rows = range.rows();
    let header: Vec<String> =
        rows.next().ok_or_else(|| ImportError::Invalid("Arkusz jest pusty.".into()))?.iter().map(|c| header_key(&cell_text(c))).collect();
    if !header.iter().any(|k| k == "last" || k == "first") {
        return Err(ImportError::Invalid(
            "Nie znaleziono kolumn „Nazwisko” ani „Imię” w pierwszym wierszu. Użyj szablonu z programu.".into(),
        ));
    }

    let mut src = ImportSource::default();
    for (n, row) in rows.enumerate() {
        let mut p = ImportedPerson::default();
        let mut any = false;
        for (i, cell) in row.iter().enumerate() {
            let Some(key) = header.get(i).filter(|k| !k.is_empty()) else { continue };
            let t = cell_text(cell);
            if t.is_empty() {
                continue;
            }
            any = true;
            match key.as_str() {
                "last" => p.last_name = t,
                "first" => p.first_name = t,
                "maiden" => p.maiden_name = t,
                "gender" => p.gender = parse_gender(&t),
                "birth_date" => p.birth_date = t,
                "birth_place" => p.birth_place = t,
                "birth_country" => p.birth_country = t,
                "birth_voiv" => p.birth_voivodeship = t,
                "death_date" => p.death_date = t,
                "death_place" => p.death_place = t,
                "death_country" => p.death_country = t,
                "death_voiv" => p.death_voivodeship = t,
                "cemetery" => p.cemetery = t,
                "occupation" => p.occupation = t,
                "notes" => p.notes.push(t),
                _ => {}
            }
        }
        if !any {
            continue;
        }
        if !p.is_usable() {
            src.warnings.push(format!("Wiersz {}: brak imienia i nazwiska, pominięty.", n + 2));
            continue;
        }
        p.add_birth_residence();
        src.persons.push(p);
    }
    Ok(src)
}

/// Writes an empty template: an "Osoby" sheet (headers) and an "Instrukcja" sheet.
pub fn write_template(path: &Path) -> Result<(), ImportError> {
    let xl = |e: rust_xlsxwriter::XlsxError| ImportError::Invalid(format!("Nie można zapisać szablonu: {e}"));
    let mut wb = Workbook::new();
    let head = Format::new().set_bold().set_background_color(0xDCEBE0);
    let text = Format::new().set_num_format("@"); // prevents dates from being turned into numbers
    {
        let ws = wb.add_worksheet();
        ws.set_name("Osoby").map_err(xl)?;
        for (i, (_, title, width, _)) in COLUMNS.iter().enumerate() {
            let col = i as u16;
            ws.write_with_format(0, col, *title, &head).map_err(xl)?;
            ws.set_column_width(col, *width).map_err(xl)?;
            ws.set_column_format(col, &text).map_err(xl)?;
        }
        ws.set_freeze_panes(1, 0).map_err(xl)?;
    }
    {
        let ws = wb.add_worksheet();
        ws.set_name("Instrukcja").map_err(xl)?;
        let bold = Format::new().set_bold();
        ws.write_with_format(0, 0, "Jak wypełnić arkusz „Osoby”", &bold).map_err(xl)?;
        let lines = [
            "Jeden wiersz = jedna osoba. Nie zmieniaj nazw kolumn i nie usuwaj ich; wolno zostawić puste.",
            "Wymagane jest imię lub nazwisko. Reszta jest dowolna.",
            "Daty wpisuj jako zwykły tekst w dowolnym zapisie: 22 lutego 1968, ok. 1918, 1890?, przed 1844.",
            "Płeć: M lub K.",
            "Miejsce urodzenia staje się pierwszym miejscem zamieszkania osoby (do mapy migracji).",
            "Przed zapisem program pokaże podgląd i poprosi o potwierdzenie; osoby możesz odznaczyć.",
            "",
            "Kolumny:",
        ];
        for (i, l) in lines.iter().enumerate() {
            ws.write(i as u32 + 1, 0, *l).map_err(xl)?;
        }
        for (i, (_, title, _, hint)) in COLUMNS.iter().enumerate() {
            let r = (lines.len() + i) as u32 + 1;
            ws.write(r, 0, *title).map_err(xl)?;
            ws.write(r, 1, *hint).map_err(xl)?;
        }
        ws.set_column_width(0, 28.0).map_err(xl)?;
        ws.set_column_width(1, 60.0).map_err(xl)?;
    }
    wb.save(path).map_err(xl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn naglowki() {
        assert_eq!(header_key("Nazwisko panieńskie"), "maiden");
        assert_eq!(header_key(" DATA  Urodzenia "), "birth_date");
        assert_eq!(header_key("Województwo urodzenia"), "birth_voiv");
        assert_eq!(header_key("coś innego"), "");
    }

    #[test]
    fn data_z_numeru_seryjnego() {
        // 1968-02-22 = serial 24 890 (1899-12-30 + 24 920 dni)
        let (y, m, d) = civil_from_days(24_890 - 25_569);
        assert_eq!(polish_date(y, m, d), "22 lutego 1968");
        let (y, m, d) = civil_from_days(36_586 - 25_569);
        assert_eq!(polish_date(y, m, d), "1 marca 2000");
        let (y, m, d) = civil_from_days(0);
        assert_eq!((y, m, d), (1970, 1, 1));
    }
}
