// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse Foto - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Full-screen result, "Save as…", scanning, save options, menu, skins, language, help.

// ---------- full-screen result and "Save as…" ----------
function fullScreenResult() {
  const bmp = after.bmp;
  if (!bmp) { toast(t("save.noFile"), true); return; }
  const ov = document.createElement("div"); ov.className = "fsview";
  ov.innerHTML = `<div class="vbox"><canvas></canvas></div><div class="fshint">${esc(t("fs.hint"))}</div>`;
  document.body.appendChild(ov);
  const v = new Viewer(ov.querySelector(".vbox"), "fs"); v.setBitmap(bmp);
  const close = () => { document.removeEventListener("keydown", onKey, true); ov.remove(); };
  const onKey = (e) => { if (e.key === "Escape" || e.key === "F11") { e.preventDefault(); e.stopPropagation(); close(); } };
  document.addEventListener("keydown", onKey, true);
  ov.addEventListener("dblclick", close);
  setTimeout(() => ov.querySelector(".fshint")?.remove(), 3500);
}
async function saveAsDialog() {
  if (!app.cur) { toast(t("save.noFile"), true); return; }
  const base = app.cur.name.replace(/\.[^.]+$/, "");
  const path = await window.__TAURI__.dialog.save({ title: t("sa.title"), defaultPath: `${base}_retusz.jpg`, filters: [{ name: "JPG", extensions: ["jpg", "jpeg"] }, { name: "TIFF", extensions: ["tif", "tiff"] }, { name: "PNG", extensions: ["png"] }] });
  if (!path) return;
  setBusy(true);
  try { const p = await invoke("save_as", { settings: app.S, brush: app.brush, path, jpegQuality: app.prefs.jpegQuality, tiffLzw: app.prefs.tiffLzw }); toast(t("sa.done", { name: p.split(/[\\/]/).pop() })); }
  catch (e) { toast(String(e), true); } finally { setBusy(false); }
}

// ---------- skanowanie (WIA) ----------
// A scanned file goes STRAIGHT to the source directory, the file list refreshes at once, and after the window closes the last scan is opened.
const SCAN_AREAS = [["scan.areaFull", 0, 0], ["9 × 13 cm", 9, 13], ["10 × 15 cm", 10, 15], ["13 × 18 cm", 13, 18], ["15 × 21 cm", 15, 21], ["A5 (14,8 × 21 cm)", 14.8, 21], ["A4 (21 × 29,7 cm)", 21, 29.7]];
const SCAN_DPIS = [100, 150, 200, 300, 400, 600, 1200];
async function scanDialog() {
  if (!app.srcDir) { const d = await pickDir("dir.src"); if (!d) return; await loadDir(d); }
  const sp = app.prefs.scan ?? (app.prefs.scan = { deviceId: "", dpi: 300, color: 3, area: 0, format: "jpg", askMeta: false });
  const scanned = [];
  const areaLabel = (a) => (a[0].startsWith("scan.") ? t(a[0]) : a[0]);
  const body = `<div class="grid">
    <div class="full"><label>${esc(t("scan.device"))}</label><div class="pathrow"><select id="scDev"></select><button id="scRefresh">${esc(t("scan.refresh"))}</button></div></div>
    <div><label>${esc(t("scan.dpi"))}</label><select id="scDpi">${SCAN_DPIS.map((d) => `<option value="${d}">${d} DPI</option>`).join("")}</select></div>
    <div><label>${esc(t("scan.color"))}</label><select id="scColor"><option value="3">${esc(t("scan.cColor"))}</option><option value="2">${esc(t("scan.cGray"))}</option><option value="0">${esc(t("scan.cBw"))}</option></select></div>
    <div><label>${esc(t("scan.area"))}</label><select id="scArea">${SCAN_AREAS.map((a, i) => `<option value="${i}">${esc(areaLabel(a))}</option>`).join("")}</select></div>
    <div><label>${esc(t("scan.format"))}</label><select id="scFmt"><option value="jpg">JPG</option><option value="tif">TIFF</option><option value="png">PNG</option></select></div>
    <div class="full"><label>${esc(t("scan.prefix"))}</label><input id="scPrefix"></div>
    <div class="full"><label class="chk"><input type="checkbox" id="scMeta"> <span>${esc(t("scan.askMeta"))}</span></label></div>
    <div class="full hint" id="scInfo"></div></div>`;
  await openDialog({
    title: t("scan.title"), wide: true, bodyHtml: body,
    onOpen: async (ov) => {
      const q = (id) => ov.querySelector("#" + id), info = (m) => (q("scInfo").textContent = m);
      q("scPrefix").value = await invoke("scan_default_prefix"); q("scDpi").value = sp.dpi; q("scColor").value = sp.color; q("scArea").value = sp.area; q("scFmt").value = sp.format; q("scMeta").checked = sp.askMeta;
      const loadDevices = async () => {
        info(t("scan.searching"));
        try {
          const list = await invoke("scan_list");
          q("scDev").innerHTML = list.map((d) => `<option value="${esc(d.id)}">${esc(d.name)}</option>`).join("") || `<option value="">${esc(t("scan.none"))}</option>`;
          if (list.some((d) => d.id === sp.deviceId)) q("scDev").value = sp.deviceId;
          info(list.length ? "" : t("scan.noneHelp"));
          if (list.length) updateDpiLimit();
        } catch (e) { info(String(e)); }
      };
      const updateDpiLimit = async () => {
        const id = q("scDev").value; if (!id) return;
        try { const max = await invoke("scan_max_dpi", { deviceId: id }); [...q("scDpi").options].forEach((o) => (o.disabled = +o.value > max)); if (+q("scDpi").value > max) q("scDpi").value = [...q("scDpi").options].filter((o) => !o.disabled).pop()?.value ?? 300; } catch { /* the driver gave no maximum */ }
      };
      q("scRefresh").onclick = loadDevices; q("scDev").onchange = updateDpiLimit;
      const opts = async () => {
        sp.deviceId = q("scDev").value; sp.dpi = +q("scDpi").value; sp.color = +q("scColor").value; sp.area = +q("scArea").value; sp.format = q("scFmt").value; sp.askMeta = q("scMeta").checked; savePrefs();
        const a = SCAN_AREAS[sp.area];
        return { device_id: sp.deviceId, dpi: sp.dpi, color: sp.color, width_cm: a[1], height_cm: a[2], format: sp.format, jpeg_quality: app.prefs.jpegQuality, tiff_lzw: app.prefs.tiffLzw, dir: app.srcDir, prefix: q("scPrefix").value.trim() };
      };
      const run = async (cmd) => {
        const o = await opts();
        if (cmd === "scan_run" && !o.device_id) { toast(t("scan.noDevice"), true); return; }
        let meta = null;
        if (sp.askMeta) { meta = await askMeta(app.lastMeta ?? {}); if (meta) app.lastMeta = meta; }
        ov.querySelectorAll("button").forEach((b) => (b.disabled = true)); info(t("scan.working"));
        try {
          const r = await invoke(cmd, { options: o, meta });
          if (r.path) {
            scanned.push(r.path);
            const name = r.path.split(/[\\/]/).pop();
            // the driver may silently refuse the chosen resolution — say so loudly, the original may not be at hand again
            if (cmd === "scan_run" && r.dpi && r.dpi !== o.dpi) { const m = t("scan.dpiMismatch", { want: o.dpi, got: r.dpi, name }); info(m); toast(m, true); }
            else info(r.dpi ? t("scan.savedDpi", { name, dpi: r.dpi }) : t("scan.saved", { name }));
            await loadDir(app.srcDir);
          }
          else info(t("scan.cancelled"));
        } catch (e) { info(String(e)); toast(String(e), true); }
        finally { ov.querySelectorAll("button").forEach((b) => (b.disabled = false)); }
      };
      ov.__scan = () => run("scan_run"); ov.__scanWin = () => run("scan_dialog");
      loadDevices();
    },
    buttons: [
      { id: "close", label: t("close") },
      { id: "win", label: t("scan.windowsDialog"), keepOpen: true, action: (_, ov) => { ov.__scanWin(); throw new Error("keep"); } },
      { id: "go", label: t("scan.go"), cls: "primary", keepOpen: true, action: (_, ov) => { ov.__scan(); throw new Error("keep"); } },
    ],
  });
  if (scanned.length) { const f = app.files.find((x) => samePath(x.path, scanned[scanned.length - 1])); if (f) openFile(f); }
}
$("btnScan").onclick = scanDialog;

// ---------- opcje zapisu ----------
function bindPrefs() {
  const map = [["optAlsoJpeg", "alsoJpeg"], ["optSuffix", "addSuffix"], ["optLzw", "tiffLzw"]];
  for (const [id, k] of map) { $(id).checked = app.prefs[k]; $(id).onchange = (e) => { app.prefs[k] = e.target.checked; savePrefs(); }; }
  $("optQuality").value = app.prefs.jpegQuality;
  $("optQuality").onchange = (e) => { app.prefs.jpegQuality = Math.max(50, Math.min(100, +e.target.value || 92)); e.target.value = app.prefs.jpegQuality; savePrefs(); };
  $("optTreeCopy").checked = app.prefs.treeCopy; $("optTreeCopy").onchange = (e) => { app.prefs.treeCopy = e.target.checked; savePrefs(); };
  $("chkSync").checked = app.prefs.syncViews; $("chkFull").checked = app.prefs.fullPreview;
}
let saveTimer;
function savePrefs() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => invoke("set_settings", { value: { ...app.prefs, srcDir: app.srcDir, destDir: app.destDir, last: app.S, lang: I18N.lang } }).catch(() => {}), 400);
}

// ---------- menu, skins, language, help ----------
const SKINS = ["light", "sepia", "dark", "green"];
function setSkin(s) { app.prefs.skin = s; document.documentElement.dataset.theme = s; savePrefs(); before.draw(); after.draw(); }
function setLanguage(l) { setLang(l); buildSliders(); syncControls(); buildBrushPanel(); drawPresets($("presetSel").value); renderFiles(); document.title = t("app.title"); savePrefs(); }
function menuItems(name) {
  switch (name) {
    case "file": return [
      { label: t("sa.menu"), run: saveAsDialog }, { label: t("fs.menu"), run: fullScreenResult },
      { label: t("scan.menu"), run: scanDialog }, { label: t("meta.menu"), run: metaDialog }, null,
      { label: t("menu.pickSrc"), run: () => $("btnSrc").click() }, { label: t("menu.pickDest"), run: () => $("btnDest").click() }, null,
      { label: t("menu.quit"), run: () => window.close() },
    ];
    case "view": return [
      { label: t("view.rotL"), run: () => rotate(-90) }, { label: t("view.rotR"), run: () => rotate(90) }, null,
      { label: t("view.fit"), run: () => $("btnFit").click() }, { label: "100%", run: () => $("btn100").click() },
    ];
    case "options": return [
      { label: t("mem.menu"), run: memoryDialog },
      { label: t("seed.menu"), run: seedDialog }, { label: t("unk.menu"), run: unknownDialog }, null,
      { label: t("opt.straightenCheck"), checked: app.prefs.autoStraightenCheck, run: () => { app.prefs.autoStraightenCheck = !app.prefs.autoStraightenCheck; savePrefs(); } },
      { label: t("opt.straightenApply"), checked: app.prefs.autoStraightenApply, run: () => { app.prefs.autoStraightenApply = !app.prefs.autoStraightenApply; savePrefs(); } }, null,
      { label: t("opt.skin"), disabled: true, run() {} },
      ...SKINS.map((s) => ({ label: "   " + t("skin." + s), checked: app.prefs.skin === s, run: () => setSkin(s) })), null,
      { label: t("opt.language"), disabled: true, run() {} },
      ...Object.entries(I18N.LANGS).map(([k, v]) => ({ label: "   " + v, checked: I18N.lang === k, run: () => setLanguage(k) })),
    ];
    default: return [{ label: t("help.how"), run: showHelp }, { label: t("up.menu"), run: updatesMenu }, { label: t("help.about"), run: showAbout }];
  }
}
document.querySelectorAll("#menubar [data-menu]").forEach((b) => (b.onclick = (e) => { const r = b.getBoundingClientRect(); popup(r.left, r.bottom, menuItems(b.dataset.menu)); e.stopPropagation(); }));
async function showHelp() {
  await openDialog({ title: t("help.how"), wide: true, bodyHtml: `<div style="white-space:pre-wrap;max-height:60vh;overflow:auto;line-height:1.5">${esc(t("help.text"))}</div>`, buttons: [{ id: "ok", label: t("close"), cls: "primary" }] });
}
document.addEventListener("click", (e) => {
  if (!e.target.closest("[data-site]")) return;
  e.preventDefault(); // the page opens in the browser, never inside the program's window
  invoke("open_site", { lang: I18N.lang }).catch((err) => toast(String(err), true));
});
async function showAbout() {
  const inf = await invoke("info").catch(() => ({ version: "?" }));
  await openDialog({ title: t("help.about"), bodyHtml: `<div class="about"><img class="runes" src="img/telchar_runes.png" alt=""><div class="name">Nosse Foto</div><div class="ver">${esc(t("about.version", { v: inf.version }))}</div><p>${esc(t("about.text"))}</p><p>${esc(t("about.site"))} <a href="#" data-site>www.nogrod.eu</a></p><p class="hint">${esc(t("about.license"))}</p></div>`, buttons: [{ id: "ok", label: t("close"), cls: "primary" }] });
}
