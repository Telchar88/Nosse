# Plan prac / Roadmap

Projekt przechodzi z prywatnego programu do otwartego. Kolejność (bez terminów):

1. **Porządki w repozytorium** — dane testowe wyłącznie fikcyjne, brak danych osobowych i prywatnych skryptów, licencje zależności i modeli (`cargo-deny`, `THIRD_PARTY_NOTICES`).
2. **Jakość kodu** — `cargo fmt`/`clippy` bez uwag, rozbicie dużych plików (zrobione: `main.rs` obu aplikacji, `photo.js`, `app.js`; dalej `facecmd.rs`), testy interfejsu w prawdziwym oknie, testy wydajności na dużych bazach, tłumaczenie komentarzy na angielski.
3. **Dokumentacja** — instrukcja użytkownika (PL/EN), architektura, specyfikacje formatów (`.genpak`, kopia drzewa, opis wydania), `CONTRIBUTING`, `SECURITY`, opis prywatności i danych biometrycznych.
4. **CI/CD** — GitHub Actions (build, testy, lint, audyt zależności), powtarzalne wydania z podpisem.
5. **Produkt przed 1.0** — wybór folderu drzewa, dane domyślnie w Dokumentach, pierwsze uruchomienie, migracja z wersji C#, kompletne tłumaczenia.
6. **Dystrybucja** — podpis cyfrowy (SignPath Foundation dla projektów open source), `winget`.
7. **Linux** — budowanie i testy razem z wersją Windows pakiet `.deb` i skrypt repozytorium APT (zrobione); dalej klucz podpisujący i publikacja repozytorium.

Projekt jest rozwijany bez presji czasu; zgłoszenia błędów i uwagi użytkowników są mile widziane po opublikowaniu repozytorium.