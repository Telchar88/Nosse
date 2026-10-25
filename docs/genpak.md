# Format paczki `.genpak` (wersja 1)

Wspólny dla wersji Linux (Rust) i Windows (C#). Ten dokument jest źródłem prawdy dla obu stron;
kod odniesienia: `crates/genea-sync`, schemat: `crates/genea-db/migrations/*.sql`.

## Zawartość

`.genpak` to zwykły ZIP (deflate). Nazwy wpisów zawsze z ukośnikami `/` i w UTF-8.

| Wpis | Opis |
|---|---|
| `manifest.json` | `format` = `"genpak"`, `format_version` (1), `schema_version` (= `PRAGMA user_version` bazy), `created_at` (RFC 3339, UTC), `source_db_id`, `source_app`, `source_platform`, `file_count` |
| `dane.sqlite` | cała baza w schemacie Genei (SQLite) |
| `pliki/<ścieżka>` | pliki osób; `<ścieżka>` = `media_files.file_path` (względna do katalogu danych) |

Czytnik odrzuca paczkę, gdy `format_version` lub `schema_version` jest nowsze niż zna.
Wpisy ze ścieżką zawierającą `..`, `\`, ścieżkę bezwzględną lub pustą są odrzucane (ochrona przed zapisem poza katalogiem danych).

## Konwencje danych (obowiązują obie strony)

- **Identyfikatory:** UUID jako tekst, małe litery, z myślnikami (`0192f0c4-...`). Nowe rekordy: UUID v7.
- **Czas:** tekst RFC 3339 w UTC (`2026-10-24T11:46:00+00:00` lub `...Z`). Nie porównujemy czasów między maszynami do rozstrzygania konfliktów; służą informacyjnie.
- **Usuwanie:** `deleted_at` ustawione = rekord usunięty (miękko). Nic nie jest kasowane fizycznie, żeby porównanie odróżniało „usunięto" od „brakuje".
- **Ścieżki plików:** względne, `/` jako separator, bez `..`. Nazwy elementów bezpieczne w Windows i Linuksie (bez `\ / : * ? " < > |`, bez kropki/spacji na końcu, bez nazw `CON`, `NUL`, `COM1`… — patrz `folders::sanitize`).
- **Skrót pliku:** SHA-256 zawartości, szesnastkowo, małymi literami (`media_files.sha256`).
- **Daty osób:** wolny tekst. `birth_year` to osobna liczba wyliczona z daty (pierwsze 4 cyfry 1000–2199).
- **Skrót rekordu (`hash`):** SHA-256 z pól rekordu w ustalonej kolejności, każde pole UTF-8 zakończone bajtem `0x00`. Dla `persons` kolejność: first_name, last_name, maiden_name, gender, birth_date, birth_year (jako tekst, puste gdy brak), birth_place, birth_country, birth_voivodeship, death_date, death_place, death_country, death_voivodeship, death_cemetery, notes. Dla innych tabel: patrz `crates/genea-db/src/repo.rs`. Zmiana kolejności lub pól = nowa wersja formatu.
- **Wyliczenia** (tekst): `gender` Male/Female/Unknown; `relationships.kind` ParentChild/Spouse/Sibling/Other (ParentChild: osoba 1 = rodzic, osoba 2 = dziecko; Spouse: osoba 1 = mąż, osoba 2 = żona).

## Manifest: pola dodane do synchronizacji (wszystkie opcjonalne dla starych paczek)

- `export_id`: UUID tego eksportu. Eksportująca baza zapamiętuje swój stan z tej chwili (wszystkie rekordy jako pola) pod tym identyfikatorem; trzyma kilka ostatnich eksportów.
- `origin_db_id`, `origin_export_id`: jeśli eksportująca baza jest kopią zaimportowaną z cudzej paczki, tu jest identyfikator tamtej bazy i jej eksportu. Dzięki temu baza-rodzic, dostając paczkę od kopii, odzyskuje wspólny punkt wyjścia (stan z `origin_export_id`) i może scalać trójstronnie już za pierwszym razem.
- Eksportowana baza `dane.sqlite` nie zawiera historii wymiany (`sync_state`, `sync_exports`, `sync_export_log` są czyszczone w kopii).

## Tryby pracy z paczką

1. **Pełny eksport / import:** import tylko do pustej bazy. Pliki weryfikowane SHA-256; foldery osób odtwarzane z `tree_persons.folder_path`. Kopia dostaje **nowy** `meta.db_id`, poprzedni zapisuje w `meta.origin_db_id` (a `export_id` paczki w `meta.origin_export_id`), oraz zapamiętuje stan wszystkich rekordów jako stan bazowy dla bazy źródłowej.
2. **Porównanie:** raport bez zmian w bazie: dla każdej tabeli liczby rekordów takich samych, nowych w paczce, tylko lokalnych, zmienionych w paczce, zmienionych lokalnie, konfliktów; oraz lista różnic rekord po rekordzie z polami.
3. **Uzupełnianie / scalanie:** po podglądzie, w jednej transakcji; użytkownik może pominąć dowolny rekord i rozstrzyga konflikty pole po polu.

### Algorytm scalania (obie strony muszą go stosować tak samo)

- Rekord = wiersz tabeli o danym UUID; jego treść to pola z `TABLES` w `crates/genea-db/src/rawsync.rs` (bez `id`, `created_at`, `modified_at`, `hash`) plus pseudopole `deleted` („1", gdy `deleted_at` jest ustawione). Kolumna `hash` NIE bierze udziału w porównywaniu: różnice liczymy z samych pól. Liczby porównujemy jako tekst w postaci najkrótszej (np. `50.06`).
- Wersje: **lokalna** (L), **z paczki** (R), **bazowa** (B = to, co partner miał przy ostatnim scaleniu; zapamiętane pola w `sync_state`, a przy pierwszej wymianie ze stanu z `origin_export_id`).
- Dla każdego pola: L = R → bez zmian; L = B → przyjmij R; R = B → zostaw L; inaczej konflikt. Bez wersji bazowej każda różnica jest konfliktem.
- Rekord tylko w paczce → nowy (chyba że lokalnie jest już to samo powiązanie pod innym UUID: `tree_persons` po (drzewo, osoba), `relationships` po (rodzaj, para; małżeństwo bez względu na kolejność), `media_files` po (osoba, `sha256`); wtedy duplikat jest pomijany). Rekord tylko lokalny → bez zmian.
- Usunięcie po jednej stronie i edycja pól po drugiej to konflikt na polu `deleted`.
- Po zastosowaniu, dla każdego rekordu obecnego w paczce i niepominiętego, zapamiętujemy wersję z paczki jako bazową. Rekordy pominięte nie zmieniają stanu bazowego (zmiana z paczki wróci przy następnym porównaniu).
- Pliki: dla zapisanych rekordów `media_files` brakujące pliki są wypakowywane z `pliki/` i weryfikowane SHA-256; istniejący plik o innej zawartości nie jest nadpisywany (ostrzeżenie). Dla nowych `tree_persons` tworzone są foldery osoby z podfolderami.

## Co musi zrobić wersja Windows (C#)

1. Dodać kolumnę `Guid` (unikalną) do każdej tabeli, która ma trafić do paczki; wypełnić istniejące rekordy; dodać `CreatedAt`, `ModifiedAt`, `Hash`, `DeletedAt`. Zmiany wyłącznie dodające (projekty siostrzane czytają tę samą bazę MSSQL).
2. Eksport: zapis `dane.sqlite` w schemacie z `migrations/` (klucze obce zamienione z `int` na UUID, ścieżki plików przeliczone na względne z `/`), `manifest.json`, pliki w `pliki/`. Biblioteka: `Microsoft.Data.Sqlite` + `System.IO.Compression`.
3. Import: odwrotnie, z mapowaniem UUID → `int` Id.
4. Synchronizacja po stronie C#: dodać tabelę stanu partnera i stanu eksportów (jak `0005_sync_state.sql`, `0006_sync_exports.sql`) albo odpowiednik, `export_id`/`origin_*` w manifeście, algorytm scalania z tego dokumentu, oraz zapamiętywanie stanu przy eksporcie. Ścieżki plików po zmianie nazwy folderu osoby muszą iść za folderem (jak w Windows) lub różnice wyjdą jako zmiany pola `file_path`.
5. Miejsca zamieszkania (`residences`, schemat v3): `street`, `house_number`, `flat_number`, `city`, `region`, `country`, `latitude`/`longitude` (REAL, mogą być NULL), `date_from`/`date_to` (wolny tekst), `reason` (Unknown, Birth, Marriage, Work, War, Education, Family, Other; kolejne wartości z Windows dopisać po uzgodnieniu).
6. Pliki osoby: jeden rekord `media_files` na plik osoby, `file_path` wskazuje kopię w folderze tego drzewa, w którym plik dodano. Kopie w folderach innych drzew tej samej osoby są fizyczne, ale bez osobnego rekordu (tak jak w wersji Windows). `kind`: Photo/Document/Other; `certificate_type`: None/BirthCertificate/MarriageCertificate/DeathCertificate.
7. `tree_persons.gedcom_id` (schemat v4): identyfikator osoby z pliku GEDCOM w obrębie drzewa (puste, jeśli osoba nie pochodzi z importu). W Windows odpowiada `Persons.GedcomId`; przy eksporcie przenieść do wiersza `tree_persons` danego drzewa.
8. Uwaga: schemat Linuksa pokrywa na razie drzewa, osoby, relacje, miejsca zamieszkania, zdarzenia i pliki. Pozostałe tabele z wersji Windows (świadkowie i rodzice chrzestni, tropy, pytania, źródła, osadzenia twarzy…) dochodzą kolejnymi migracjami (`0003_...`); do tego czasu eksport z Windows ich nie obejmuje i nie należy ich zgadywać.
