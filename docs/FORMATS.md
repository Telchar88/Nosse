# Formaty plików / File formats

Formaty, które program zapisuje lub czyta poza własną bazą. Paczka wymiany `.genpak` ma osobny dokument: [`genpak.md`](genpak.md).
Wszystkie pliki tekstowe są w UTF-8. Przykłady używają fikcyjnych danych.

## 1. Kopia drzewa (ZIP) — `genea-tree`

Menu *Drzewa → Utwórz kopię…*. Kod: `crates/genea-sync/src/treepack.rs`. Zwykły ZIP (deflate), wpisy z `/`:

| Wpis | Zawartość |
|---|---|
| `dane.json` | dane drzewa (poniżej) |
| `pliki/<ścieżka>` | pliki osób z drzewa; `<ścieżka>` = `media_files.file_path` (względna do katalogu danych) |

```json
{
  "format": "genea-tree",
  "format_version": 1,
  "schema_version": 9,
  "created_at": "2026-10-28T10:00:00+00:00",
  "tree_name": "Rodzina Testowa",
  "tree_folder": "Rodzina Testowa",
  "order": ["trees", "persons", "tree_persons", "..."],
  "tables": {
    "persons": [ { "id": "…", "created_at": "…", "modified_at": "…", "fields": { "first_name": "Jan", "last_name": "Nowak" } } ]
  }
}
```

- Zakres: osoby drzewa, relacje, których **oba** końce są w drzewie, oraz ich zdarzenia, miejsca, pliki, źródła i dane badawcze.
- **Odtwarzanie zawsze tworzy NOWE drzewo**: wszystkie identyfikatory są przemapowane (nic istniejącego nie jest nadpisywane), nazwa kolizyjna dostaje dopisek „(z kopii)”, a folder drzewa — numer. Cała baza zapisywana jest w jednej transakcji; przy błędzie wypakowane pliki są usuwane.
- Pliki sprawdzane SHA-256 (z `media_files.sha256`); ścieżki z `..`, `\` lub bezwzględne są odrzucane.
- Kopia z nowszym `format_version` lub `schema_version` niż zna program jest odrzucana.

## 2. Opis wydania — `genea.json` + `genea.json.sig`

Kod: `crates/genea-update`. Publikowany razem z paczką w wydaniu; adres domyślny: `…/releases/latest/download/genea.json`.

```json
{
  "format": 2,
  "program": "Genea",
  "wersja": "2.0.3",
  "paczka": "https://…/Genea_2.0.3.zip",
  "rozmiar": 52000000,
  "sha256": "A1B2…(64 znaki)",
  "zmiany": "- co nowego…",
  "data": "2026-10-28"
}
```

- **Podpis:** ECDSA P-256 + SHA-256 po *dokładnych bajtach* pliku `genea.json`, format IEEE P1363 (r‖s, 64 bajty), zapisany w Base64 w `genea.json.sig`. Program sprawdza go kluczami publicznymi wbudowanymi w plik wykonywalny (`klucze_aktualizacji.json`: główny i zapasowy) **zanim** użyje jakiejkolwiek wartości z opisu.
- **Paczka** (`Genea_<wersja>.zip`) zawiera: `wersja.txt` (musi równać się `wersja`), `genea-app.exe`, `genea-photo-app.exe`, `genea-launcher.exe`, `models/*.onnx`. Adres paczki musi być `https://` (lub `http://127.0.0.1` w testach); rozmiar i SHA-256 są sprawdzane podczas pobierania.
- Nazwa `genea.json` (a nie `aktualizacja.json`) jest celowa: starsze programy (C#) pytają o inny plik i nie widzą nowych paczek.
- Klucz prywatny nie jest w repozytorium. Klucz testowy `crates/genea-update/tests/fixtures/` służy wyłącznie testom.

## 3. Stan instalacji — `stan.txt`

W katalogu instalacji, tekst `klucz=wartość`, jeden w wierszu (CRLF). Czyta i zapisuje go program startowy, aplikacje i instalator.

| Klucz | Znaczenie |
|---|---|
| `current` | wersja uruchamiana (`wersje\<current>\`) |
| `previous` | poprzednia wersja (do powrotu) |
| `pending` | wersja przygotowana przez aktualizację; program startowy włączy ją przy następnym starcie |
| `confirmed` | `1` — bieżąca wersja doszła do głównego okna |
| `attempts` | ile razy uruchomiono bieżącą wersję bez potwierdzenia |
| `rejected` | wersje wycofane po nieudanym starcie (`;` jako separator) — nie są proponowane ponownie |

Zasada powrotu: gdy `confirmed=0` i `attempts≥1`, a `previous` istnieje, program startowy pyta, czy wrócić. Zapis przez plik tymczasowy i podmianę.

## 4. Pliki ustawień

| Plik | Gdzie | Zawartość |
|---|---|---|
| `location.json` | `%APPDATA%\pl.genea.app` | `{"data_dir": "<ścieżka>"}` — wskaźnik na katalog danych; brak pliku = katalog domyślny |
| `settings.json` | katalog danych | `backup` (włączone, folder, ile kopii/dni/miesięcy), `services` + `services_seed` (serwisy wyszukiwania), `default_tree_id`, `exchange_dir` |
| `aktualizacje.json` | `%APPDATA%\pl.genea.app`, `…\pl.genea.foto` | `auto_check`, `last_check`, `skipped`, `manifest_url` |
| `ustawienia.json`, `presety.json`, `kolejka.json` | `%APPDATA%\pl.genea.foto` | ustawienia i presety retuszu, kolejka zdjęć |

Pliki są odczytywane tolerancyjnie (nieznane klucze ignorowane, brakujące — domyślne), więc starsza wersja czyta ustawienia zapisane przez nowszą.

## 5. Kopie zapasowe bazy

`<katalog danych>\kopie\` (lub folder z ustawień). Nazwa: `Genea_rrrrMMdd_ggmmss.sqlite` — kopia **automatyczna** podlega rotacji; `Genea_rrrrMMdd_ggmmss_<dopisek>.sqlite` (np. `_przed_scalaniem`, `_przed_aktualizacja_2.0.3`) to kopia **ręczna**, której rotacja nigdy nie usuwa. Rotacja zostawia sumę: N najnowszych + najnowsza z każdego z ostatnich D dni + najnowsza z każdego z ostatnich M miesięcy (domyślnie 10 / 14 / 12). Czas kopii brany jest z nazwy, nie z daty pliku.

## 6. GEDCOM i Excel

- **Import GEDCOM:** 5.5/5.5.1; kodowanie wykrywane (BOM UTF-8/UTF-16, UTF-8, a w ostateczności Windows-1250, w którym starsze programy zapisują „ANSI”); daty zapisywane po polsku („22 lutego 1968”, „ok. 1918”, „między 1734 a 1793”). Nazwisko panieńskie/po mężu (`_MARNM`) jest rozstrzygane jednoznacznie albo zostaje w notatce.
- **Eksport GEDCOM:** 5.5.1, UTF-8 z BOM, CRLF; rekordy `FAM` odtwarzane z małżeństw i relacji rodzic–dziecko. Daty zapisywane jako tekst programu (bez konwersji do formatu GEDCOM).
- **Excel:** szablon importu osób (*Drzewa → Szablon Excel…*) oraz arkusz inspekcji `Inspekcja_drzewa.xlsx` w folderze drzewa: braki dat i adresów na żółto, poprawki wczytywane po `ID` osoby; wczytanie poprawek poprzedza kopia bazy.
