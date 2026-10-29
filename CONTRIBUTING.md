# Jak współtworzyć projekt / Contributing

Dziękujemy za zainteresowanie! Projekt jest na wczesnym etapie, więc przed większą zmianą **otwórz zgłoszenie (issue)** i opisz, co chcesz zrobić.

## Zasada nadrzędna: dane użytkownika

To program do rodzinnych archiwów — czyjeś skany, zdjęcia i dziesiątki lat pracy. Dlatego:

- **Zmiany schematu bazy są wyłącznie dokładające** (nowe tabele, nowe kolumny z wartością domyślną; nowy plik w `crates/genea-db/migrations/`, nigdy edycja wydanego). Dzięki temu powrót do poprzedniej wersji programu jest bezpieczny.
- **Operacje nieodwracalne** (scalanie osób, naprawy plików, wczytywanie poprawek) robią najpierw kopię bazy i pokazują podgląd.
- **Nigdy nie kasujemy plików użytkownika** bez jego wyraźnej zgody; usunięcie rekordu w bazie nie usuwa pliku z dysku.
- **Testy używają wyłącznie fikcyjnych danych.** Nie dodawaj prawdziwych osób, nazwisk rodzinnych ani zdjęć, także w komentarzach i przykładach.

## Budowanie i testy

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --features genea-update/sign -- -D warnings
cargo test --workspace --features genea-update/sign
```

Zależności sprawdza cargo deny check (licencje zgodne z GPL, znane luki, źródła; konfiguracja w deny.toml) - po dodaniu lub aktualizacji zależności uruchom je i odśwież THIRD_PARTY_NOTICES.md.

Przed pull requestem wszystkie trzy polecenia muszą przejść bez uwag (to samo sprawdza CI). Model SFace pobierz według `models/README.md`.

## Nagłówki licencji

Każdy nowy plik .rs, .js, .css lub .ps1 zaczyna się od dwóch linii:

```text
SPDX-License-Identifier: GPL-3.0-or-later
SPDX-FileCopyrightText: 2026 The authors of this project
``` 
(w komentarzu odpowiednim dla języka: // , #  albo /* */ w CSS). Test crates/genea-core/tests/naglowki_licencji.rs pilnuje tego w CI.

## Styl

- Rust: `rustfmt` (konfiguracja w repozytorium), bez ostrzeżeń `clippy`. Wyjątki (`#[allow(...)]`) zawsze z krótkim uzasadnieniem w komentarzu.
- Komentarze wyjaśniają **dlaczego**, nie **co**. Nowy kod i komentarze — po angielsku; istniejące polskie komentarze tłumaczymy stopniowo.
- Interfejs: zwykły HTML/JS bez frameworka (`crates/*/ui/`); teksty wyłącznie przez pliki `locales/<aplikacja>/<kod>.json` (angielski jest bazowy, polski musi mieć te same klucze; nowy język = nowy plik, zob. `locales/README.md`).
- Każda poprawka błędu dostaje test, który bez niej by nie przeszedł.

## Zgłaszanie błędów

Opisz kroki, wersję programu (Pomoc → O programie) i system. **Nie dołączaj prawdziwych danych genealogicznych** — jeśli potrzebny jest plik, zrób minimalny przykład z fikcyjnymi osobami. Luki bezpieczeństwa zgłaszaj zgodnie z `SECURITY.md`, nie publicznie.

## Licencja

Wkład jest przyjmowany na licencji projektu, GPL-3.0-or-later.