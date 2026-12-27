<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 The authors of this project -->
# Budowanie na Linuksie

Nosse i Nosse Foto budują się na Linuksie z tych samych źródeł co w Windowsie. Całość robi jeden skrypt, który działa w katalogu ze
źródłami — może to być klon repozytorium albo zwykła kopia katalogu (np. na dysku sieciowym lub rozpakowane archiwum).

> **Stan (grudzień 2026):** zbudowane i uruchomione na Debianie 13 i Ubuntu 24.04 (w WSL). Osobnej gałęzi nie ma: obie wersje powstają
> z `main`, a CI kompiluje i testuje każdą zmianę także na Ubuntu 24.04. Jeśli coś się wysypie, do zgłoszenia wystarczy wynik
> `bash tools/linux/build.sh 2>&1 | tail -40`.
> Pakiet `.deb` i repozytorium APT zbudujesz jednym poleceniem (niżej). Repozytorium nie jest jeszcze opublikowane, więc na razie
> aktualizujesz, budując nowszą wersję źródeł.

## Szybko

```bash
cd /ścieżka/do/katalogu/ze/źródłami
bash tools/linux/build.sh --fetch-model      # sprawdza system, pobiera model twarzy, buduje
bash tools/linux/build.sh --install          # (opcjonalnie) instaluje w ~/.local z wpisami w menu
```

Wynik: `dist-linux/Nosse-<wersja>/` z programami `nosse` i `nosse-foto`, katalogiem `models/` i ikonami. Pierwszy build trwa kilkanaście minut,
kolejne — kilkadziesiąt sekund.

## Pakiet `.deb` (Ubuntu, Mint, Debian)

```bash
bash tools/linux/deb.sh --fetch-model                  # buduje dist-linux/nosse_<wersja>_amd64.deb
sudo apt install ./dist-linux/nosse_<wersja>_amd64.deb # instaluje (dociąga brakujące biblioteki) albo aktualizuje
sudo apt purge nosse                                   # odinstalowuje razem z wpisem repozytorium; dane w katalogu domowym zostają
```

Jeden pakiet zawiera Nosse, Nosse Foto i modele twarzy. Programy są w menu oraz pod poleceniami `nosse` i `nosse-foto`. Skrypt przyjmuje też
opcje `build.sh`, np. `--test`. Pakiet zbudowany na Ubuntu 24.04 sprawdzono na czystym Ubuntu 24.04 i Debianie 13.

Jeśli wcześniej użyto `build.sh --install`, usuń tamtą kopię (polecenie wypisuje skrypt po instalacji) — inaczej w menu będą dwa wpisy,
a polecenie `nosse` może uruchamiać starą wersję.

## Repozytorium APT (aktualizacje razem z systemem)

Pakiet zbudowany z kluczem `tools/linux/nosse-apt.asc` sam dopisuje repozytorium (`/etc/apt/sources.list.d/nosse.sources`). Wystarczy raz
zainstalować plik `.deb`, a następne wersje przychodzą przez `apt upgrade` i menedżer aktualizacji systemu. Aktualizacje wyłącza zmiana
`Enabled: yes` na `Enabled: no` w tym pliku. Przejście systemu na nowe wydanie zwykle samo wyłącza obce repozytoria, więc potem trzeba je
włączyć z powrotem. `apt remove` zostawia wpis, `apt purge` usuwa także jego.

System nie zna bazy Nosse, więc kopię „przed aktualizacją” robi sam program: przy pierwszym uruchomieniu nowej wersji, zanim zmieni bazę.

Dla właściciela projektu: całe wydanie (Windows i Linux) prowadzi okno `nosse-publish-app` — buduje pakiet w WSL z ostatniego commita,
podpisuje repozytorium i po potwierdzeniu planu wysyła je w dobrej kolejności. Potrzebuje dystrybucji WSL z klonem projektu i kluczem;
inne niż domyślne (`Ubuntu-24.04`, konto `nosse`, katalog `~/Nosse`) podaje się w `NOSSE_WSL_DISTRO`, `NOSSE_WSL_USER` i `NOSSE_WSL_DIR`.

To samo ręcznie:

```bash
bash tools/linux/apt-repo.sh --new-key   # RAZ: klucz podpisujący (pyta o hasło) i jego część publiczna do repozytorium
bash tools/linux/deb.sh                  # pakiet z wpisem repozytorium
bash tools/linux/apt-repo.sh             # podpisane repozytorium w dist-linux/apt/; niczego nie wysyła
```

- **Klucz prywatny** zostaje w `~/.gnupg` i nigdy nie trafia do repozytorium. Zrób jego kopię poza komputerem (polecenie wypisuje skrypt):
  bez niego zainstalowane programy nie przyjmą już żadnej aktualizacji.
- **Nowa treść = nowy numer wersji.** Pakiet o tym samym numerze nie zostanie zaktualizowany.
- **Miejsce:** adres w pakiecie to `https://github.com/Telchar88/Nosse/releases/download/apt/`, czyli pliki stałego wydania z tagiem `apt`.
  Utwórz je jako *pre-release*, żeby nigdy nie zostało „Latest” — z „Latest” korzystają aktualizacje Windows. Wysyłaj najpierw pakiet `.deb`,
  a po nim pliki spisu, na końcu `InRelease`. Repozytorium to zwykły katalog plików, więc może leżeć na dowolnym serwerze (`NOSSE_APT_URL`).

Aktualizację sprawdzono na czystym Ubuntu 24.04 i Debianie 13 z lokalnego serwera, który przekierowuje pobieranie jak GitHub.
Zmieniony spis, podpis albo pakiet system odrzuca.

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

## Na jakim systemie budować

Zbudowany program działa na systemie z tą samą lub nowszą biblioteką glibc, ale nie ze starszą. Wersję dla innych buduj więc na najstarszym
systemie, który ma ją uruchomić. Budowa na Ubuntu 24.04 wymaga glibc 2.39, czyli Ubuntu 24.04, Minta 22, Debiana 13 lub nowszych
(Debian 12 jest za stary).

## Z Windowsa, przez WSL

Nie trzeba osobnego komputera. W PowerShellu:

```powershell
wsl --install Ubuntu-24.04
```

Dalej w oknie Ubuntu zainstaluj wymagania z listy wyżej, sklonuj repozytorium i uruchom skrypt. Trzymaj źródła w systemie plików Linuksa
(np. `~/Nosse`), nie w `/mnt/c/…`: budowanie na dysku Windows jest znacznie wolniejsze. Katalog `target/` z testami zajmuje około 14 GB.

WSL wystarcza do budowania i testów. Przed wydaniem sprawdź jednak program na zwykłym pulpicie Linuksa (menu, okna wyboru plików, grafika).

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
- pliki osób (zdjęcia, skany): `~/Dokumenty/Nosse` lub `~/Documents/Nosse` (wg ustawień systemu); gdy konto nie ma katalogu dokumentów:
  `~/.local/share/pl.nosse.app/Nosse`

Wszystko zmienisz w programie: *Opcje → Baza danych i położenie plików*. Odinstalowanie (komenda wypisywana po `--install`) nie rusza danych.

## Znane ograniczenia

- Linux rozróżnia wielkość liter: `A.jpg` i `a.jpg` to dwa pliki. Jeśli w danych z Windowsa nazwa w bazie różni się tylko wielkością liter
  od nazwy na dysku, program zgłosi brak pliku (*Kontrola plików i folderów*); wystarczy zmienić nazwę pliku na dysku.
- Skanowanie ze skanera (WIA) działa tylko w Windowsie; w Linuksie przycisk zgłosi błąd. Skan można zrobić innym programem i otworzyć plik.
- Instalator i aktualizacje „z poziomu programu” są dla Windowsa; w Linuksie okno aktualizacji mówi, jak zaktualizować tę kopię. Program startowy `nosse-launcher` nie jest tu potrzebny.
- Jeśli okno zostaje puste lub rzuca błąd GPU w niektórych środowiskach (Wayland + stare sterowniki), spróbuj
  `WEBKIT_DISABLE_DMABUF_RENDERER=1 ~/.local/bin/nosse`.
