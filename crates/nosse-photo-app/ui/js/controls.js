// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse Foto - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Sliders, presets, tool tabs, the brush panel.

// ---------- suwaki, presety ----------
function buildSliders() {
  $("sliders").innerHTML = SLIDERS.map((g) => `<div class="section" style="margin-top:12px;font-size:12px;text-transform:uppercase;color:var(--muted)">${esc(t(g.group))}</div>` +
    g.items.map(([k, mn, mx]) => `<div class="sl"><div class="row"><span>${esc(t("s." + k))}</span><b data-v="${k}">0</b></div><input type="range" data-k="${k}" min="${mn}" max="${mx}" step="1" value="0"></div>`).join("")).join("");
  $("sliders").addEventListener("input", (e) => { const k = e.target.dataset.k; if (k) { app.S[k] = +e.target.value; syncControls(false); settingsChanged(); } });
  $("sliders").addEventListener("dblclick", (e) => { const k = e.target.dataset.k; if (k) { app.S[k] = DEFAULT_S[k]; syncControls(); settingsChanged(); } });
  document.querySelectorAll("#panelSliders .checks input").forEach((cb) => (cb.onchange = () => { app.S[cb.dataset.k] = cb.checked; settingsChanged(); }));
}
function syncControls(all = true) {
  document.querySelectorAll("#sliders input[data-k]").forEach((el) => { if (all) el.value = app.S[el.dataset.k]; });
  document.querySelectorAll("#sliders b[data-v]").forEach((el) => (el.textContent = app.S[el.dataset.v]));
  document.querySelectorAll("#panelSliders .checks input").forEach((cb) => (cb.checked = !!app.S[cb.dataset.k]));
}
function settingsChanged() {
  const sel = $("presetSel"); if (sel.value !== "") { app.S.name = "Własne"; sel.value = ""; } // i18n-ignore: stored default preset name
  savePrefs(); scheduleRender(); syncQueueEntry();
}
function drawPresets(selectName) {
  $("presetSel").innerHTML = `<option value="">${esc(t("preset.custom"))}</option>` + app.presets.map((p) => `<option value="${esc(p.name)}">${esc(p.name)}</option>`).join("");
  $("presetSel").value = selectName ?? "";
  $("btnPresetDel").disabled = !selectName || app.builtinNames.includes(selectName);
}
$("presetSel").onchange = () => {
  const p = app.presets.find((x) => x.name === $("presetSel").value);
  if (p) { app.S = { ...DEFAULT_S, ...p }; syncControls(); savePrefs(); scheduleRender(0); syncQueueEntry(); }
  $("btnPresetDel").disabled = !p || app.builtinNames.includes(p.name);
};
$("btnPresetSave").onclick = async () => {
  const name = await askText(t("preset.save"), t("preset.name"));
  if (!name) return;
  if (app.builtinNames.some((n) => n.toLowerCase() === name.toLowerCase())) { toast(t("preset.builtinTaken"), true); return; }
  app.presets = app.presets.filter((p) => p.name.toLowerCase() !== name.toLowerCase());
  app.presets.push({ ...app.S, name });
  await invoke("save_user_presets", { presets: app.presets });
  drawPresets(name); toast(t("preset.saved", { name }));
};
$("btnPresetDel").onclick = async () => {
  const name = $("presetSel").value; if (!name || app.builtinNames.includes(name)) return;
  if (!(await askConfirm(t("preset.del"), esc(t("preset.delAsk", { name })), t("preset.del"), true))) return;
  app.presets = app.presets.filter((p) => p.name !== name);
  await invoke("save_user_presets", { presets: app.presets }); drawPresets("");
};

// ---------- tool tabs and the brush panel ----------
function showTool(tool) {
  app.tool = tool;
  document.querySelectorAll("#toolTabs button").forEach((b) => b.classList.toggle("on", b.dataset.tool === tool));
  $("panelSliders").hidden = tool !== "sliders"; $("panelBrush").hidden = tool !== "brush"; $("panelTree").hidden = tool !== "tree"; $("panelQueue").hidden = tool !== "queue";
  if (tool === "tree") ensureLink(false).then(() => { if (!app.facesDone) recognizeFaces(); }).catch((e) => toast(String(e), true));
  before.draw(); after.draw();
}
document.querySelectorAll("#toolTabs button").forEach((b) => (b.onclick = () => showTool(b.dataset.tool)));
function buildBrushPanel() {
  $("brushModes").innerHTML = BRUSH_MODES.map((m) => `<button data-m="${m}" class="${m === app.brushMode ? "on" : ""}">${esc(t("b.m." + m))}</button>`).join("");
  $("brushModes").onclick = (e) => { const m = e.target.dataset.m; if (!m) return; app.brushMode = m; buildBrushPanel(); };
  const defs = [["size", 2, 80, "b.size"], ["softness", 0, 100, "b.softness"], ["strength", 10, 100, "b.strength"]];
  $("brushSliders").innerHTML = defs.map(([k, mn, mx, lb]) => `<div class="sl"><div class="row"><span>${esc(t(lb))}</span><b>${app.brush[k]}</b></div><input type="range" data-bk="${k}" min="${mn}" max="${mx}" value="${app.brush[k]}"></div>`).join("");
  $("brushSliders").oninput = (e) => { const k = e.target.dataset.bk; if (!k) return; app.brush[k] = +e.target.value; e.target.closest(".sl").querySelector("b").textContent = e.target.value; if (k !== "size") scheduleRender(); };
}
$("btnUndoBrush").onclick = async () => { if (await invoke("brush_undo")) { await refreshOverlay(); scheduleRender(0); } };
$("btnClearBrush").onclick = async () => { await invoke("brush_clear"); await refreshOverlay(); scheduleRender(0); };
