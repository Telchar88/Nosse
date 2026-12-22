// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Application startup (once this file is loaded, the rest of the scripts from index.html work).

// ---------- the database is gone (a disconnected drive, a renamed folder) ----------
const startupProblem = I18N.ready.then(() => invoke("startup_problem")).catch(() => null);
function missingDbScreen(path) {
  for (const el of document.body.children) el.inert = true; // the rest of the window has no data to work on
  const d = updOverlay(t("nodb.title"));
  d.body.innerHTML = `<p>${esc(t("nodb.text"))}</p><p><b>${esc(path)}</b></p><p class="hint">${esc(t("nodb.hint"))}</p>`;
  const use = async (create) => {
    const dir = await pickFolder(t(create ? "nodb.new" : "nodb.pick"));
    if (!dir) return;
    try { await invoke("use_database_folder", { path: dir, create }); await invoke("restart_app"); } catch (e) { toast(String(e), true); }
  };
  updButtons(d, [
    { label: t("nodb.retry"), cls: "primary", run: () => invoke("restart_app") },
    { label: t("nodb.pick"), run: () => use(false) },
    { label: t("nodb.new"), run: async () => { if (await askConfirm(t("nodb.new"), esc(t("nodb.newAsk")), t("nodb.new"))) use(true); } },
    { label: t("up.dbQuit"), run: () => invoke("quit_app").catch(() => window.close()) },
  ]);
}

// ---------- start ----------
(async function init() {
  await I18N.ready;
  if (await startupProblem) return; // shell.js, loaded last, shows the screen
  try {
    const inf = await invoke("info");
    try { state.defaultTreeId = await invoke("get_default_tree"); } catch { state.defaultTreeId = null; }
    await loadTrees();
    try { const w = await invoke("welcome_info"); if (w) await welcomeDialog(w); } catch { /* the welcome is optional */ }
  } catch (e) { toast(t("start.failed", { err: e }), true); }
})();
