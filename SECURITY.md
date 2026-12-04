# Bezpieczeństwo / Security

## Zgłaszanie luk

Jeśli znajdziesz lukę (np. możliwość uruchomienia obcego kodu przez plik GEDCOM/paczkę, wyjście poza katalog danych, obejście sprawdzania podpisu aktualizacji), **nie zgłaszaj jej publicznie**. Napisz prywatnie do właściciela projektu (kontakt zostanie podany w repozytorium po publikacji; do tego czasu — przez prywatną wiadomość na GitHubie). Odpowiemy możliwie szybko i uzgodnimy termin ujawnienia.

## Co chronimy

- **Dane użytkownika lokalnie:** baza SQLite i pliki nie opuszczają komputera; program nie wysyła telemetrii.
- **Aktualizacje:** opis wydania i paczka są weryfikowane podpisem cyfrowym (ECDSA P-256) i sumą SHA-256 przed instalacją; klucz prywatny nie jest w repozytorium. Klucze publiczne są wbudowane w program (`crates/nosse-update/klucze_aktualizacji.json`).
- **Pliki z zewnątrz** (GEDCOM, Excel, paczki `.genpak`, kopie drzew ZIP): ścieżki zapisane w tych plikach są sprawdzane i nie mogą wskazywać poza katalog danych.
- **Dane biometryczne:** odciski twarzy powstają lokalnie, tylko po potwierdzeniu człowieka, i można je skasować w programie.

## Klucz testowy w repozytorium

`crates/nosse-update/tests/fixtures/klucz_testowy_dotnet.pem` to klucz **wyłącznie testowy** z jawnym hasłem w teście — nie podpisuje żadnych wydań i nie jest wbudowany w program.