// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Genea - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Application startup (once this file is loaded, the rest of the scripts from index.html work).

// ---------- start ----------
(async function init() {
  await I18N.ready;
  try {
    const inf = await invoke("info");
    try { state.defaultTreeId = await invoke("get_default_tree"); } catch { state.defaultTreeId = null; }
    await loadTrees();
    try { const w = await invoke("welcome_info"); if (w) await welcomeDialog(w); } catch { /* the welcome is optional */ }
  } catch (e) { toast(t("start.failed", { err: e }), true); }
})();
