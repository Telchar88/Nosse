# Architektura / Architecture

> **EN in short.** Two desktop apps (Tauri 2, Rust backend, plain HTML/JS frontend) share one SQLite database and one data folder:
> *Nosse* (family trees, documents, GEDCOM/Excel import, record reader) and *Nosse Foto* (photo restoration, local face recognition).
> Logic lives in small Rust crates without GUI dependencies; the apps are thin layers of Tauri commands over them.
> User data comes first: additive-only migrations, backups before risky operations, no network use except update checks and maps.

## 1. Podział na crate'y

```
nosse-core ──────────────┬─ nosse-db ──┬─ nosse-sync     (paczki .genpak, kopia drzewa ZIP)
 model, daty, foldery,   │             ├─ nosse-import   (GEDCOM, Excel, arkusz inspekcji)
 serwisy wyszukiwania    │             ├─ nosse-migrate  (jednorazowa migracja z wersji C#)
                         │             └──────────────┐
nosse-geo (mapa, geokodowanie)                        ├─ nosse-app        (okno: Nosse)
nosse-exif ── nosse-photo-core (obraz, twarze) ───────┼─ nosse-photo-app  (okno: Nosse Foto)
nosse-update (podpis, pobieranie, instalacja) ────────┴─ nosse-launcher, nosse-publish
```

| Crate | Zadanie | Zależności wewnętrzne |
|---|---|---|
| `nosse-core` | model danych (osoba, relacja, fakty), parsowanie dat, nazwy folderów, szablony serwisów wyszukiwania. **Bez bazy i GUI.** | — |
| `nosse-db` | SQLite: migracje, repozytorium, kopie zapasowe, scalanie osób, kontrola spójności i plików, pokrycie przodków, odciski twarzy | core |
| `nosse-sync` | paczki wymiany `.genpak`, porównywanie i scalanie, kopia pojedynczego drzewa | core, db |
| `nosse-import` | import GEDCOM/Excel (podgląd → zapis), eksport GEDCOM, arkusz inspekcji | core, db |
| `nosse-migrate` | przeniesienie danych z dawnej wersji (zrzut JSON z MSSQL) do SQLite | core, db |
| `nosse-geo` | geokodowanie (Nominatim) i kafelki OpenStreetMap z pamięcią podręczną | — |
| `nosse-exif` | własny czytnik/zapis EXIF (TIFF/JPEG): metadane **nie mogą zginąć** przy retuszu | — |
| `nosse-photo-core` | obróbka obrazu w czystym Ruście (filtry, retusz, prostowanie) i rozpoznawanie twarzy (ONNX przez `tract`) | exif |
| `nosse-update` | podpis ECDSA opisu wydania, pobranie i sprawdzenie paczki, katalogi wersji, `stan.txt` | — |
| `nosse-launcher` | program startowy: włącza nową wersję, proponuje powrót, gdy nie wystartowała | update |
| `nosse-publish` | narzędzie właściciela: paczka, podpis, instalator, pakiet i repozytorium Linuksa (przez WSL) | update |
| `nosse-app`, `nosse-photo-app` | okna (Tauri 2): polecenia dla interfejsu + pliki `ui/` | wszystkie powyżej |

Zasada: **logika w crate'ach bibliotecznych, aplikacje cienkie.** Nowa funkcja zaczyna się w `core`/`db`/…, z testem, a dopiero potem dostaje polecenie Tauri.

## 2. Gdzie leżą dane

```
<katalog danych>/                      domyślnie %APPDATA%\pl.nosse.app; zmienia się w Opcje → Baza danych
  genea.sqlite                         baza (WSPÓLNA dla Nosse i Nosse Foto)
  settings.json                        kopie zapasowe, serwisy, drzewo domyślne, folder wymiany
  kopie/                               Nosse_rrrrMMdd_ggmmss[_dopisek].sqlite
  cache/                               kafelki mapy
  <folder drzewa>/<Nazwisko>/<Nazwisko>_<Imię>_<Rok>/{zdjecia,dokumenty,inne}/
%APPDATA%\pl.nosse.app\location.json   wskaźnik do katalogu danych ({"data_dir": "..."})
%APPDATA%\pl.nosse.app\aktualizacje.json
%APPDATA%\pl.nosse.foto\               ustawienia.json, presety.json, kolejka.json, aktualizacje.json
<instalacja>\Nosse.exe, NosseFoto.exe  program startowy (jeden plik pod dwiema nazwami)
<instalacja>\stan.txt, wersje\<x.y.z>\, pobrane\
```

- **Ścieżki w bazie są względne** do katalogu danych i zapisane z `/` (`Rodzina/Nowak/Nowak_Jan_1900/zdjecia/a.jpg`). Dzięki temu katalog danych można przenieść, a paczki działają na innym komputerze i systemie. Ścieżka z `..`, `\` albo dyskiem jest odrzucana (`nosse_core::files::safe_join`).
- Folder osoby jest zapisany w `tree_persons.folder_path` i to z niego korzystają **wszystkie** operacje na plikach; nazwa wyliczana z danych osoby służy tylko do założenia nowego folderu (inaczej zmiana nazwiska rozdzieliłaby pliki).
- Nosse Foto otwiera tę samą bazę (`link.rs`); gdy jej nie ma, zakłada ją w tym samym miejscu.

## 3. Baza danych

SQLite, schemat w `crates/nosse-db/migrations/NNNN_*.sql`, wersja w `PRAGMA user_version`. Tabele:

| Grupa | Tabele |
|---|---|
| Rdzeń | `trees`, `persons`, `tree_persons` (osoba może być w wielu drzewach), `relationships` |
| Życiorys | `events`, `event_participants`, `residences`, `sources` |
| Pliki | `media_files` (ścieżka względna, SHA-256, rodzaj, typ aktu) |
| Badania | `research_leads`, `research_questions`, `research_log`, `review_items`, `person_comments` |
| Twarze | `face_embeddings`, `photo_face_marks` |
| Czytnik aktów | `scan_books`, `scan_files`, `scan_bookmarks` |
| Techniczne | `meta`, `sync_state`, `sync_exports`, `sync_export_log`, `legacy_ids` |

Konwencje wspólne (szczegóły i skróty rekordów: [`genpak.md`](genpak.md)): identyfikatory UUID v7 jako tekst; czas RFC 3339 UTC; **usuwanie miękkie** (`deleted_at`); daty osób to wolny tekst (`"ok. 1918"`, `"22 lutego 1968"`), `birth_year` wyliczany osobno.

**Reguły zmian schematu** (pilnują tego testy migracji i odczyt „nowszej bazy”):
1. Nowy plik na końcu listy w `migrate.rs`; **nigdy** edycja wydanego.
2. Tylko zmiany dokładające: nowa tabela, nowa kolumna z wartością domyślną. Dzięki temu starsza wersja programu otwiera nowszą bazę (`Db::open_with(.., allow_newer)`), a powrót po nieudanej aktualizacji jest bezpieczny.
3. Nowa tabela powiązana z osobą trafia do `OWNED_BY_PERSON` (usuwanie), `merge_person::PERSON_TABLES` (scalanie), listy w `treepack.rs` (kopia drzewa) i do `rawsync::TABLES` (synchronizacja).

## 4. Interfejs

- `crates/*/ui/`: zwykły HTML/CSS/JS **bez frameworka**; skrypty z `index.html` ładują się po kolei w jednym zakresie globalnym (kolejność ma znaczenie, ostatni jest `start.js`). Teksty wyłącznie przez pliki tłumaczeń `locales/<aplikacja>/<kod>.json` (bazowy jest angielski; osadza je `nosse-core/build.rs`, UI pobiera poleceniem `locales`; nowy język = nowy plik, zob. `locales/README.md`).
- Interfejs woła `window.__TAURI__.core.invoke("polecenie", { argumentyCamelCase })`; po stronie Rust to funkcje `#[tauri::command]` z argumentami `snake_case` (Tauri tłumaczy). Lista poleceń: makro `all_commands!` w `main.rs`.
- Moduły poleceń Nosse (`crates/nosse-app/src/`): `trees`, `persons`, `checks`, `transfer`, `research`, `backups`, `services`, `storage`, `settings`, `exchange`, `import`, `family`, `facts`, `residences`, `media`, `reader`, `acts`, `updates`. Nosse Foto: `files`, `editing`, `output`, `batchqueue`, `prefs`, `scancmd`, `facecmd`, `bulkfaces`, `updates`.
- **Testy poleceń** (`ipc_tests.rs` w obu aplikacjach) wywołują je przez prawdziwy IPC Tauri (mock runtime, tymczasowa baza) i sprawdzają, że każde polecenie użyte w JS istnieje.

## 5. Najważniejsze przepływy

- **Zapis osoby:** zmiana imienia/nazwiska/roku może przenieść folder osoby we wszystkich jej drzewach; ścieżki plików idą za folderem (`rename_media_prefix`).
- **Dodanie pliku osobie:** kopia do folderu osoby w *każdym* jej drzewie, SHA-256 chroni przed dublem; ten sam plik pod tą samą nazwą z inną treścią → pytanie (nadpisz / zachowaj oba / pomiń).
- **Import GEDCOM/Excel:** podgląd → wybór osób → zapis w jednej transakcji; osoba o znanym id GEDCOM w drzewie jest pomijana, nic nie jest nadpisywane.
- **Operacje nieodwracalne** (scalanie osób, wczytanie poprawek z arkusza, synchronizacja, aktualizacja programu) najpierw robią kopię bazy z dopiskiem (`przed_scalaniem`, `przed_inspekcja`, …), której rotacja nie usuwa; bez udanej kopii nic się nie dzieje.
- **Usuwanie osoby/drzewa:** jedna funkcja `stage_delete_person` sprząta wszystkie tabele osoby; źródło używane przez cudzy fakt przechodzi na tę osobę. Plików na dysku nie kasujemy.
- **Aktualizacja:** opis wydania (`nosse.json`) i jego podpis → sprawdzenie kluczami wbudowanymi w program → paczka (rozmiar + SHA-256) → kopia bazy → rozpakowanie do `wersje\<x>.tmp` → `pending` w `stan.txt` → restart przez program startowy, który włącza wersję i liczy nieudane starty. Formaty: [`FORMATS.md`](FORMATS.md).
- **Rozpoznawanie twarzy:** modele ONNX (YuNet, SFace) lokalnie; zapisywane są wyłącznie odciski **potwierdzone przez człowieka**; propozycje filtrowane po latach życia osoby.

## 6. Bezpieczeństwo i prywatność w kodzie

- Brak telemetrii. Sieć: sprawdzanie aktualizacji (https, podpis), kafelki mapy i geokodowanie (OSM), wyszukiwarki otwierane w przeglądarce użytkownika.
- Pliki z zewnątrz (GEDCOM, Excel, paczki, ZIP) są traktowane jako niezaufane: ścieżki sprawdzane, limity rozmiarów, brak rozpakowywania poza katalog.
- Klucz prywatny podpisu wydań nigdy nie jest w repozytorium (`SECURITY.md`).

## 7. Jakość: co sprawdza CI

`cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace`, `cargo deny check` (licencje zgodne z GPL, znane luki, źródła). Szczegóły: [`CONTRIBUTING.md`](../CONTRIBUTING.md).
