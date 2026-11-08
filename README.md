# Genea

**PL** — Program do prowadzenia drzew genealogicznych na własnym komputerze, bez chmury i bez kont. Dane (baza SQLite, zdjęcia, skany, dokumenty) leżą w folderze, który wskażesz. Dwie aplikacje w jednym projekcie:

- **Genea** — drzewa, osoby, rodziny, fakty ze źródłami, zdjęcia i dokumenty, import GEDCOM/Excel, czytnik aktów (księgi parafialne), mapa pokrycia przodków, kontrola danych, scalanie duplikatów, kopie zapasowe, synchronizacja paczkami.
- **Genea Foto** — retusz i prostowanie starych zdjęć i skanów, rozpoznawanie twarzy (lokalnie), opis w metadanych, skanowanie (WIA), kolejka obróbki. Pracuje na tej samej bazie co Genea.

**EN** — A desktop program for keeping family trees on your own computer: no cloud, no accounts. Your data (SQLite database, photos, scans, documents) lives in a folder you choose. Two applications share one project: *Genea* (trees, people, sources, documents, GEDCOM/Excel import, record reader, data checks, backups) and *Genea Foto* (photo restoration, local face recognition, metadata, scanning).

## Status / Stan

Projekt we wczesnej fazie (wersja 2.0.x, **beta**). Powstał jako przepisanie wcześniejszej wersji w C#; jest funkcjonalny i ma ponad 200 testów, ale interfejs był dotąd sprawdzany głównie przez autora. **Rób kopie zapasowe** — program robi je sam przed ryzykownymi operacjami, ale nie zastąpi to twojej własnej. Plan prac: [docs/ROADMAP.md](docs/ROADMAP.md) (w przygotowaniu).

Early-stage (2.0.x, **beta**), a rewrite of an earlier C# program. Functional and tested, but the UI has mostly been exercised by its author. Keep your own backups.

## Prywatność / Privacy

Wszystko dzieje się lokalnie, bez telemetrii. Połączenia sieciowe: sprawdzanie aktualizacji (podpisane wydania), kafelki mapy i geokodowanie (OpenStreetMap), wyszukiwarki genealogiczne otwierane w przeglądarce. Rozpoznawanie twarzy działa wyłącznie na twoim komputerze; zapamiętywane są tylko odciski potwierdzone przez człowieka i można je skasować w programie.

Everything is local, no telemetry. Network use: update checks (signed releases), map tiles and geocoding (OpenStreetMap), genealogy sites opened in your browser. Face recognition runs only on your machine.

## Budowanie / Building

Wymagania: Rust (stable), Windows 10/11 z WebView2 albo Linux (skrypt `tools/linux/build.sh`, patrz [docs/BUILD_LINUX.md](docs/BUILD_LINUX.md)). Model SFace pobierz według [models/README.md](models/README.md).

```bash
cargo test --workspace
cargo build --release -p genea-app -p genea-photo-app -p genea-launcher
```

Struktura (`crates/`): `genea-core` (model, daty, foldery), `genea-db` (SQLite, migracje, kopie), `genea-sync` (paczki `.genpak`, kopie drzew), `genea-import` (GEDCOM, Excel, inspekcja), `genea-geo`, `genea-exif`, `genea-photo-core` (obróbka obrazu w czystym Ruście), `genea-update` (bezpieczne aktualizacje), `genea-launcher`, `genea-publish` (narzędzie wydań), `genea-app` i `genea-photo-app` (okna, Tauri 2). Dokumentacja: [architektura](docs/ARCHITECTURE.md), [formaty plików](docs/FORMATS.md), [paczka `.genpak`](docs/genpak.md), [plan prac](docs/ROADMAP.md).

Zasada nadrzędna: **dane użytkownika są najważniejsze** — zmiany schematu bazy są wyłącznie dokładające, a ryzykowne operacje poprzedza kopia.

## Licencja / License

[GPL-3.0-or-later](LICENSE). Modele rozpoznawania twarzy mają własne licencje (patrz [models/README.md](models/README.md)).