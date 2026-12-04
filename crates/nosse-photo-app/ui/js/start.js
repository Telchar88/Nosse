// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse Foto - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Keyboard shortcuts and startup (must be loaded LAST).

// ---------- klawisze ----------
document.addEventListener("keydown", (e) => {
  if (e.target.matches("input[type=text], input[type=number], textarea, select")) return;
  if (e.ctrlKey && e.key.toLowerCase() === "l") { e.preventDefault(); rotate(-90); }
  else if (e.ctrlKey && e.key.toLowerCase() === "r") { e.preventDefault(); rotate(90); }
  else if (e.key === "F11") { e.preventDefault(); fullScreenResult(); }
  else if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "s") { e.preventDefault(); saveAsDialog(); }
  else if (e.ctrlKey && e.key.toLowerCase() === "k") { e.preventDefault(); scanDialog(); }
  else if (e.ctrlKey && e.key.toLowerCase() === "e") { e.preventDefault(); metaDialog(); }
  else if (e.ctrlKey && e.key.toLowerCase() === "z") { e.preventDefault(); $("btnUndoBrush").click(); }
  else if (e.ctrlKey && e.key === "1") showTool("sliders");
  else if (e.ctrlKey && e.key === "2") showTool("brush");
  else if (e.ctrlKey && e.key === "3") showTool("tree");
  else if (e.ctrlKey && e.key === "4") showTool("queue");
  else if (e.ctrlKey && e.key.toLowerCase() === "q") { e.preventDefault(); queueAdd(false); }
  else if (e.key === "ArrowDown" && document.activeElement === document.body) step(1);
  else if (e.key === "ArrowUp" && document.activeElement === document.body) step(-1);
});

// ---------- start ----------
(async function init() {
  await I18N.ready;
  try {
    const s = await invoke("get_settings");
    if (s && typeof s === "object") {
      for (const k of Object.keys(app.prefs)) if (s[k] !== undefined) app.prefs[k] = s[k];
      if (s.last) app.S = { ...DEFAULT_S, ...s.last };
      if (s.lang && I18N.LANGS[s.lang]) I18N.lang = s.lang; else I18N.lang = detectLang();
      app.destDir = s.destDir || ""; app.srcDir = s.srcDir || "";
    }
  } catch { /* pierwsze uruchomienie */ }
  if (!I18N.dict[I18N.lang]) I18N.lang = detectLang();
  applyI18n(); document.title = t("app.title");
  document.documentElement.dataset.theme = app.prefs.skin;
  try { app.builtinNames = (await invoke("builtin_presets")).map((p) => p.name); app.presets = await invoke("get_presets"); } catch { app.presets = []; }
  buildSliders(); buildBrushPanel(); bindPrefs(); syncControls(); drawPresets("");
  $("destDir").value = app.destDir; $("srcDir").value = app.srcDir; $("facesWhere").value = "2"; showTool("sliders");
  if (app.srcDir) loadDir(app.srcDir);
  $("status").textContent = t("status.ready");
  loadQueue();
  updatesStartup();
})();
