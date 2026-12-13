<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 The authors of this project -->
# Translations

All text of the user interface lives here, one JSON file per language and application:

```
locales/
  nosse-app/        the main program
    en.json         English – the BASE language (defines the keys, is the fallback)
    pl.json         Polish
    de.json         German
  nosse-photo-app/  the photo retouching program
    en.json
    pl.json
    de.json
```

The files are embedded into the programs at build time (`crates/nosse-core/build.rs`). Adding a language needs **no code change**:
copy `en.json`, translate the values, save it as `<code>.json` (a two-letter ISO 639-1 code such as `de`, `uk`, `cs`) and rebuild.
The program offers every language it finds in *Options → Language* and starts in the language of the system if it is available.

## Rules

- `"_name"` is the language's **own** name as it should appear in the menu (`Deutsch`, `Українська`).
- Translate only the **values**. Never change a key.
- Keep the placeholders exactly as they are: `{n}`, `{name}`, … They are replaced by the program. You may move them within the sentence.
- Some values contain simple HTML (`<b>…</b>`, `<br>`). Keep the tags.
- A few values are **arrays** (month names, qualifiers). Keep the same number of elements in the same order.
- Plurals: keys ending in `_one`, `_few`, `_many`, `_other` are chosen with the plural rules of the language (`Intl.PluralRules`).
  Provide the forms your language needs; `_other` is always required.
- A key you do not translate simply falls back to English, so a partial translation is fine and can be completed later.
- Do not translate file extensions, program names (`Nosse`, `GEDCOM`, `.genpak`) or data values that are stored in the database.

## Checking your file

```
cargo test -p nosse-core --test locales
```

The test reports keys that do not exist in English, placeholders that differ from the English text, arrays of a different length
and keys used by the program that are missing from `en.json`. For languages other than English and Polish, untranslated keys are
only listed (`cargo test -p nosse-core --test locales -- --nocapture`), not treated as an error.

Error messages: when the program refuses something (for example "No such tree."), the backend sends a **code** and the interface shows the
text of the key `err.<code>`. Keep those texts in your file like any other. Errors that come from the operating system or a library
(a missing file, a database failure) are shown as they are, in the system's language.

The Windows installer has its own texts in `installer/Nosse.iss` (section `[CustomMessages]`, English and Polish): add a `[Languages]`
line with one of the `.isl` files shipped with Inno Setup and copy the `en.` block under your language code.

Not in these files yet: some messages of the lower layers (database, import, scanner access), the prompt for the AI chat
in the records reader and the Polish month names used to recognize dates in old data.
