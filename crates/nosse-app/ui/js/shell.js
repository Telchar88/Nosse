// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// The application shell: the sidebar with the menu, skins, language, tiles, the "About" window.
// Depends on base.js (and the following basic files) (openDialog, state, invoke, $, renderPersons, renderTrees) and i18n.js.

const THEMES = ["light", "sepia", "dark", "green"];
let appInfo = { version: "", data_dir: "", schema_version: 0 };

// ---------- skins ----------
function currentTheme() { return document.documentElement.dataset.theme || "light"; }
function setTheme(name) {
  if (!THEMES.includes(name)) name = "light";
  document.documentElement.dataset.theme = name;
  try { localStorage.setItem("genea.theme", name); } catch { /* ignoruj */ }
}
(function restoreTheme() {
  let saved = null;
  try { saved = localStorage.getItem("genea.theme"); } catch { /* ignoruj */ }
  setTheme(saved || "light");
})();

// ---------- language ----------
function switchLang(lang) {
  setLang(lang);
  refreshTexts();
}
function refreshTexts() {
  applyI18n();
  if (!state.treeId) $("treeTitle").textContent = t("tree.choose");
  renderTrees();
  renderPersons();
  updateTiles();
  updateFooter();
}

// ---------- eksport GEDCOM ----------
async function exportGedcom() {
  const tree = state.trees.find((x) => x.id === state.treeId);
  if (!tree) { toast(t("def.none"), true); return; }
  const path = await window.__TAURI__.dialog.save({ title: t("ged.save"), defaultPath: `${tree.name}.ged`, filters: [{ name: "GEDCOM", extensions: ["ged"] }] });
  if (!path) return;
  const n = await call("export_gedcom", { treeId: tree.id, path });
  toast(t("ged.done", { n }));
}

// ---------- inspection through Excel ----------
async function inspectionCreate() {
  if (!state.treeId) { toast(t("def.none"), true); return; }
  const ok = await askConfirm(t("insp.title"), t("insp.createAsk"), t("insp.createGo"));
  if (!ok) return;
  const r = await call("inspection_create", { treeId: state.treeId });
  toast(t("insp.created", { p: r.persons, m: r.missing, path: r.path }));
}
async function inspectionApply() {
  if (!state.treeId) { toast(t("def.none"), true); return; }
  const ok = await askConfirm(t("insp.title"), t("insp.applyAsk"), t("insp.applyGo"));
  if (!ok) return;
  const r = await call("inspection_apply", { treeId: state.treeId });
  await loadPersons();
  const lines = r.changes.slice(0, 200).join("\n") + (r.changes.length > 200 ? `\n… (${r.changes.length - 200})` : "");
  await openDialog({
    title: t("insp.title"), wide: true,
    bodyHtml: `<div style="margin-bottom:8px">${esc(t("insp.result", { c: r.persons_changed, m: r.marriages_changed, r: r.residences_changed + r.residences_created, s: r.marriage_skipped, u: r.unknown_rows, left: r.sheet.missing }))}</div><div class="tl-detail" style="height:300px;white-space:pre-wrap">${esc(lines || t("insp.nothing"))}</div>`,
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
  });
}

// ---------- registering new files from disk ----------
const scannedTrees = new Set(); // an automatic scan once per launch for a given tree (otherwise the message would come back on every switch)
async function registerFilesDialog(auto) {
  const treeId = state.treeId; if (!treeId) { toast(t("def.none"), true); return; }
  if (auto) { if (scannedTrees.has(treeId)) return; scannedTrees.add(treeId); }
  let info;
  try { info = await invoke("scan_new_files", { treeId }); } catch (e) { if (!auto) toast(String(e), true); return; }
  if (!info.count) { if (!auto) toast(t("rf.none")); return; }
  const list = info.by_person.slice(0, 8).map(([n, c]) => `${esc(n)} — ${c}`).join("<br>") + (info.by_person.length > 8 ? `<br>… ${esc(t("rf.more", { n: info.by_person.length - 8 }))}` : "");
  if (!(await askConfirm(t("rf.title"), esc(t("rf.ask", { n: info.count, p: info.by_person.length })) + `<br><br>${list}`, t("rf.go")))) return;
  try {
    const r = await call("register_new_files", { treeId });
    toast(t("rf.done", { n: r.added, d: r.with_description }));
    updateTiles();
  } catch { /* call() showed the message */ }
}

// ---------- tree backup to ZIP ----------
const TREEZIP_FILTER = [{ name: "ZIP", extensions: ["zip"] }];
async function treeBackup() {
  const tree = state.trees.find((x) => x.id === state.treeId);
  if (!tree) { toast(t("def.none"), true); return; }
  const stamp = new Date().toISOString().slice(0, 10);
  const path = await window.__TAURI__.dialog.save({ title: t("tz.save"), defaultPath: `${tree.name} ${stamp}.zip`, filters: TREEZIP_FILTER });
  if (!path) return;
  toast(t("tz.working"));
  const r = await call("export_tree_zip", { treeId: tree.id, path });
  toast(t("tz.done", { p: r.persons, f: r.files, mb: r.megabytes.toFixed(1) }));
  if (r.missing.length) toast(t("tz.missing", { n: r.missing.length, e: r.missing[0] }), true);
}
async function treeRestore() {
  const path = await window.__TAURI__.dialog.open({ title: t("tz.open"), multiple: false, filters: TREEZIP_FILTER });
  if (!path) return;
  let name;
  try { name = await invoke("tree_zip_name", { path }); } catch (e) { toast(String(e), true); return; }
  const ok = await askConfirm(t("tz.restoreTitle"), t("tz.restoreAsk", { name: esc(name) }), t("tz.restoreGo"));
  if (!ok) return;
  toast(t("tz.working"));
  const r = await call("import_tree_zip", { path });
  await loadTrees(r.tree_id);
  toast(t("tz.restored", { name: r.tree_name, p: r.persons, f: r.files }));
}

// ---------- the default tree (★) ----------
async function setDefaultTree(treeId = state.treeId) {
  const tree = state.trees.find((x) => x.id === treeId);
  if (!tree) { toast(t("def.none"), true); return; }
  await call("set_default_tree", { treeId: tree.id });
  state.defaultTreeId = tree.id;
  renderTrees();
  toast(t("def.set", { name: tree.name }));
}

// ---------- kafelki ----------
async function updateTiles() {
  const total = state.persons.length;
  const hasTree = !!state.treeId;
  $("tilePeople").textContent = hasTree ? total : "–";
  // Missing dates = people with an empty birth date (a year from another source does not count).
  $("tileMissing").textContent = hasTree ? state.persons.filter((p) => !(p.birth_date || "").trim()).length : "–";
  const media = ["tileActs", "tilePhotos", "tileDocs"];
  if (!hasTree) { media.forEach((id) => ($(id).textContent = "–")); return; }
  try {
    const m = await invoke("media_stats", { treeId: state.treeId });
    $("tileActs").textContent = m.certificates; $("tilePhotos").textContent = m.photos; $("tileDocs").textContent = m.documents;
  } catch { media.forEach((id) => ($(id).textContent = "–")); }
}

function updateFooter() {
  footerInfo = appInfo.data_dir ? t("status.data", { dir: appInfo.data_dir, schema: appInfo.schema_version }) : "";
  renderPersons();
}

// ---------- menu paska bocznego ----------
// Items: { id } = a click on an existing button; { label, onClick, checked } = custom; null = a separator.
function menuItems(name) {
  const act = (id) => ({ id, label: $(id).textContent || $(id).title, disabled: $(id).disabled });
  const soon = (key) => ({ label: t(key) + " — " + t("soon"), disabled: true });
  const btn = (id, labelKey) => ({ id, label: t(labelKey), disabled: $(id).disabled });
  switch (name) {
    case "trees": return [
      btn("btnNewTree", "btn.newTree"), btn("btnDelTree", "btn.delTree"), { label: t("m.setDefault"), onClick: () => setDefaultTree(), disabled: !state.treeId }, null,
      act("btnExport"), act("btnImport"), act("btnSync"), act("btnExchange"), null,
      act("btnImportPeople"), act("btnTemplate"), { label: t("m.exportGed"), onClick: exportGedcom, disabled: !state.treeId }, null,
      { label: t("m.treeBackup"), onClick: treeBackup, disabled: !state.treeId }, { label: t("m.treeRestore"), onClick: treeRestore }, null,
      { label: t("m.inspectMake"), onClick: inspectionCreate, disabled: !state.treeId }, { label: t("m.inspectApply"), onClick: inspectionApply, disabled: !state.treeId }, { label: t("m.consistency"), onClick: consistencyDialog, disabled: !state.treeId }, { label: t("m.leads"), onClick: treeLeadsDialog, disabled: !state.treeId }, { label: t("m.review"), onClick: reviewDialog, disabled: !state.treeId },
      { label: t("m.duplicates"), onClick: duplicatesDialog, disabled: !state.treeId }, { label: t("m.fileCheck"), onClick: fileCheckDialog, disabled: !state.treeId }, { label: t("m.registerFiles"), onClick: () => registerFilesDialog(false), disabled: !state.treeId }, { label: t("m.placeIndex"), onClick: placesDialog }, { label: t("m.coverage"), onClick: coverageDialog, disabled: !state.selectedId },
    ];
    case "people": return [
      btn("btnAdd", "btn.add"), btn("btnEdit", "btn.edit"), btn("btnDel", "btn.del"), null,
      { label: t("m.graphTree"), onClick: graphDialog, disabled: !state.selectedId }, { label: t("m.research"), onClick: () => { const p = state.persons.find((x) => x.id === state.selectedId); p ? personForm(p, { tab: "research" }) : toast(t("cov.selectPerson"), true); } },
      { label: t("m.addReview"), onClick: () => addToReviewDialog(state.persons.find((x) => x.id === state.selectedId)) },
    ];
    case "acts": return [{ label: t("m.reader"), onClick: readerDialog }];
    case "options": return [
      { label: t("m.backup"), onClick: backupDialog }, { label: t("m.services"), onClick: servicesDialog }, { label: t("m.database"), onClick: databaseDialog }, null,
      { label: t("opt.skin"), header: true },
      ...THEMES.map((n) => ({ label: t("skin." + n), checked: currentTheme() === n, onClick: () => setTheme(n) })),
      null,
      { label: t("opt.language"), header: true },
      ...Object.entries(I18N.LANGS).map(([k, v]) => ({ label: v, checked: I18N.lang === k, onClick: () => switchLang(k) })),
    ];
    case "help": return [{ label: t("help.about"), onClick: showAbout }, { label: t("m.updates"), onClick: updatesMenu }];
    default: return [];
  }
}

const menuEl = $("menu");
function hideMenu() { menuEl.style.display = "none"; }
function showMenu(name, anchor) {
  menuEl.innerHTML = "";
  for (const it of menuItems(name)) {
    if (!it) { menuEl.appendChild(document.createElement("hr")); continue; }
    if (it.header) {
      const h = document.createElement("div");
      h.textContent = it.label;
      h.style.cssText = "padding:4px 10px;font-size:11px;text-transform:uppercase;letter-spacing:.05em;color:var(--muted)";
      menuEl.appendChild(h);
      continue;
    }
    const b = document.createElement("button");
    b.textContent = (it.checked ? "✓ " : it.checked === false ? " " : "") + it.label;
    b.disabled = !!it.disabled;
    b.onclick = () => { hideMenu(); if (it.id) $(it.id).click(); else it.onClick(); };
    menuEl.appendChild(b);
  }
  const r = anchor.getBoundingClientRect();
  menuEl.style.display = "block";
  menuEl.style.left = r.right + 4 + "px";
  menuEl.style.top = Math.min(r.top, window.innerHeight - menuEl.offsetHeight - 8) + "px";
}
document.querySelectorAll("#sidebar [data-menu]").forEach((b) => {
  b.addEventListener("click", (e) => { e.stopPropagation(); showMenu(b.dataset.menu, b); });
});
document.addEventListener("click", hideMenu);
document.addEventListener("keydown", (e) => { if (e.key === "Escape") hideMenu(); });
window.addEventListener("blur", hideMenu);

// ---------- okno „O aplikacji" ----------
// the website speaks these languages; any other one gets the English page
const siteUrl = () => `https://www.nogrod.eu/${["pl", "en", "de"].includes(I18N.lang) ? I18N.lang : "en"}/warsztat.html`;
document.addEventListener("click", (e) => {
  if (!e.target.closest("[data-site]")) return;
  e.preventDefault(); // the page opens in the browser, never inside the program's window
  invoke("open_url", { url: siteUrl() }).catch((err) => toast(String(err), true));
});
function showAbout() {
  openDialog({
    title: t("about.title"), wide: true,
    bodyHtml: `<div class="about">
      <img class="banner" src="img/about.webp" alt="Telchar's Scripts">
      <div class="name">Nosse</div>
      <div class="ver">${esc(t("about.version", { v: appInfo.version }))}</div>
      <p>${esc(t("about.desc"))}</p>
      <p>${esc(t("about.site"))} <a href="#" data-site title="${esc(siteUrl())}">www.nogrod.eu</a></p>
      <p class="hint">${esc(t("about.platform"))}</p>
      <p class="hint">${esc(t("about.license"))}</p></div>`,
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
  });
}

// ---------- start ----------
(async function shellInit() {
  await I18N.ready;
  applyI18n();
  const missingDb = await startupProblem;
  if (missingDb) { missingDbScreen(missingDb); invoke("update_startup").catch(() => {}); return; } // the program works, only the database is gone
  try { appInfo = await invoke("info"); } catch { /* init() in start.js will show the error */ }
  if (appInfo.startup_warning) toast(appInfo.startup_warning, true);
  updateFooter();
  updateTiles();
  updatesStartup();
})();
