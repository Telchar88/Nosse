<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 The authors of this project -->
# Budowanie na Linuksie

Nosse i Nosse Foto budują się na Linuksie z tych samych źródeł co w Windowsie. Całość robi jeden skrypt, który działa w katalogu ze
źródłami — może to być klon repozytorium albo zwykła kopia katalogu (np. na dysku sieciowym lub rozpakowane archiwum).

> **Stan:** kod ma gałęzie dla systemów innych niż Windows (uprawnienia katalogu bazy `chmod 700`, czekanie na proces przez `/proc`,
> skanowanie WIA tylko w Windowsie), ale wersja Linux **nie była jeszcze budowana na prawdziwym systemie** — pierwsze uruchomienie skryptu
> jest zarazem pierwszym testem. Jeśli coś się wysypie, wynik `bash tools/linux/build.sh 2>&1 | tail -40` wystarczy do diagnozy.
> Nie ma instalatora ani aktualizacji w programie dla Linuksa: aktualizujesz, budując nowszą wersję źródeł.

## Szybko

```bash
cd /ścieżka/do/katalogu/ze/źródłami
bash tools/linux/build.sh --fetch-model      # sprawdza system, pobiera model twarzy, buduje
bash tools/linux/build.sh --install          # (opcjonalnie) instaluje w ~/.local z wpisami w menu
```

Wynik: `dist-linux/Nosse-<wersja>/` z programami `nosse` i `nosse-foto`, katalogiem `models/` i ikonami. Pierwszy build trwa kilkanaście minut,
kolejne — kilkadziesiąt sekund.

## Skąd wziąć źródła

- **Z repozytorium:** `git clone <adres> && cd <katalog>`.
- **Z Windowsa, jako jedno archiwum:** w katalogu projektu uruchom

  ```powershell
  powershell -ExecutionPolicy Bypass -File tools\zrodla.ps1 -ZModelem
  ```

  Powstaje `dystrybucja\Nosse-<wersja>-zrodla.tar.gz` (tylko pliki z ostatniego commita; z `-ZModelem` także model twarzy, więc Linuks nie potrzebuje
  internetu do modelu). Na Linuksie: `tar -xzf Nosse-<wersja>-zrodla.tar.gz && cd Nosse-<wersja>`.
- **Zwykła kopia katalogu** też wystarczy, o ile nie zabrakło plików (skrypt sprawdza `Cargo.toml` i modele). Katalogu `target/` nie kopiuj —
  zbudowane pliki z Windowsa niczemu nie służą.

## Wymagania

Skrypt sam sprawdza je i podaje polecenie instalacji dla twojej dystrybucji (nic nie instaluje i nie wymaga roota):

| Co | Po co |
|---|---|
| Rust (stable) przez [rustup](https://rustup.rs) | kompilator; skrypt podpowiada komendę |
| kompilator C, `pkg-config` | SQLite jest kompilowany razem z programem |
| WebKitGTK 4.1, libsoup 3, GTK 3 (pakiety `-dev`) | okno programu (Tauri 2) |

Debian/Ubuntu: `sudo apt install build-essential pkg-config curl file libwebkit2gtk-4.1-dev libsoup-3.0-dev libgtk-3-dev libssl-dev librsvg2-dev libxdo-dev`.
Fedora, Arch i openSUSE — polecenie wypisze skrypt. Pełna lista wymagań Tauri: <https://v2.tauri.app/start/prerequisites/#linux>.

## Opcje skryptu

| Opcja | Działanie |
|---|---|
| `--check` | tylko sprawdza wymagania |
| `--fetch-model` | pobiera model SFace z OpenCV Zoo i **sprawdza jego sumę SHA-256** (zapisaną w `models/README.md`); niezgodny plik jest kasowany |
| `--test` | przed budową uruchamia testy (`cargo test --workspace`, bez narzędzia wydań) |
| `--install` | kopiuje wynik do `~/.local/share/nosse`, dodaje `nosse` i `nosse-foto` do `~/.local/bin` oraz wpisy `.desktop` w menu aplikacji |

Bez modelu SFace Nosse Foto działa, ale nie rozpoznaje twarzy (wykrywanie YuNet jest w repozytorium).

## Gdzie są dane

Tak jak w Windowsie, osobno dla każdego konta, ale w lokalizacjach Linuksa:

- wskaźnik położenia i ustawienia: `~/.local/share/pl.nosse.app/`
- baza: `~/.nosse/<konto>/` (katalog z uprawnieniami `700`)
- pliki osób (zdjęcia, skany): `~/Dokumenty/Nosse` lub `~/Documents/Nosse` (wg ustawień systemu)

Wszystko zmienisz w programie: *Opcje → Baza danych i położenie plików*. Odinstalowanie (komenda wypisywana po `--install`) nie rusza danych.

## Znane ograniczenia

- Skanowanie ze skanera (WIA) działa tylko w Windowsie; w Linuksie przycisk zgłosi błąd. Skan można zrobić innym programem i otworzyć plik.
- Aktualizacje „z poziomu programu” i instalator są dla Windowsa. Program startowy `nosse-launcher` nie jest tu potrzebny.
- Jeśli okno zostaje puste lub rzuca błąd GPU w niektórych środowiskach (Wayland + stare sterowniki), spróbuj
  `WEBKIT_DISABLE_DMABUF_RENDERER=1 ~/.local/bin/nosse`.
