// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Genea - interfejs. Skrypty ładowane po kolei w jednym zakresie globalnym (patrz index.html); kolejność ma znaczenie.
// Uruchomienie aplikacji (po wczytaniu tego pliku działa reszta skryptów z index.html).

// ---------- start ----------
(async function init() {
  try {
    const inf = await invoke("info");
    try { state.defaultTreeId = await invoke("get_default_tree"); } catch { state.defaultTreeId = null; }
    await loadTrees();
  } catch (e) { toast("Nie udało się uruchomić: " + e, true); }
})();
