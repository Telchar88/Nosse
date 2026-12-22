// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse Foto - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// The file list, opening a photo, straightening and cropping a scan.

// ---------- files ----------
function renderFiles() {
  const ul = $("files");
  ul.innerHTML = app.files.length
    ? app.files.map((f, i) => `<li data-i="${i}" data-p="${esc(f.path)}" class="${app.cur && app.cur.path === f.path ? "sel" : ""}"><img class="th" alt=""><span class="nm" title="${esc(f.name)}">${esc(f.name)}</span><span class="st">${app.saved.has(f.path) ? "✓" : ""}</span></li>`).join("")
    : `<li class="empty">${esc(t("files.none"))}</li>`;
  ul.querySelector("li.sel")?.scrollIntoView({ block: "nearest" });
  observeThumbs(); setTimeout(thumbFallback, 500);
}
$("files").addEventListener("scroll", () => { clearTimeout(thumbFallback.t); thumbFallback.t = setTimeout(thumbFallback, 200); });
// Thumbnails: loaded only when a row enters the view; two at a time (decoding large scans is expensive).
const thumbCache = new Map(), thumbQueue = []; let thumbBusy = 0, thumbObs = null;
function observeThumbs() {
  thumbObs?.disconnect();
  thumbObs = new IntersectionObserver((es) => { for (const e of es) if (e.isIntersecting) { thumbObs.unobserve(e.target); queueThumb(e.target); } }, { root: $("files"), rootMargin: "120px" });
  $("files").querySelectorAll("li[data-p]").forEach((li) => {
    const c = thumbCache.get(li.dataset.p);
    if (c) li.querySelector("img.th").src = c; else thumbObs.observe(li);
  });
}
function queueThumb(li) { if (li.dataset.q) return; li.dataset.q = "1"; thumbQueue.push(li); pumpThumbs(); }
// a fallback: when the browser does not deliver visibility events (a background window), we load the rows visible in the list
function thumbFallback() {
  const ul = $("files"), box = ul.getBoundingClientRect();
  ul.querySelectorAll("li[data-p]").forEach((li) => { const r = li.getBoundingClientRect(); if (!li.querySelector("img.th").getAttribute("src") && r.bottom >= box.top - 120 && r.top <= box.bottom + 120) queueThumb(li); });
}
async function pumpThumbs() {
  while (thumbBusy < 2 && thumbQueue.length) {
    const li = thumbQueue.shift(); const p = li.dataset.p;
    if (!li.isConnected) continue;
    thumbBusy++;
    invoke("thumbnail", { path: p }).then((buf) => {
      const url = URL.createObjectURL(new Blob([buf], { type: "image/jpeg" })); thumbCache.set(p, url);
      if (li.isConnected) li.querySelector("img.th").src = url;
    }).catch(() => {}).finally(() => { thumbBusy--; pumpThumbs(); });
  }
}
$("files").addEventListener("click", (e) => { const li = e.target.closest("li[data-i]"); if (li) openFile(app.files[+li.dataset.i]); });
async function loadDir(dir) {
  try { app.files = await invoke("list_dir", { dir }); } catch (e) { toast(String(e), true); return; }
  app.srcDir = dir; $("srcDir").value = dir; $("srcDir").title = dir;
  renderFiles(); savePrefs();
  $("status").textContent = t("status.files", { n: app.files.length });
}
async function pickDir(titleKey) {
  const dir = await window.__TAURI__.dialog.open({ directory: true, multiple: false, title: t(titleKey) });
  return dir || null;
}
$("btnSrc").onclick = async () => { const d = await pickDir("dir.src"); if (d) loadDir(d); };
$("btnDest").onclick = async () => { const d = await pickDir("dir.dest"); if (d) { app.destDir = d; $("destDir").value = d; $("destDir").title = d; savePrefs(); } };

// ---------- prostowanie i kadr skanu ----------
let stInfo = null, stApplied = false, skipStraightenOnce = false;
function hideStraightenBar() { $("straightenBar").hidden = true; stInfo = null; }
function showStraightenBar() {
  if (!stInfo) { hideStraightenBar(); return; }
  const parts = [];
  if (stInfo.worth_straightening) parts.push(t(stApplied ? "st.skewApplied" : "st.skew", { deg: Math.abs(stInfo.angle).toFixed(1) }));
  if (stInfo.worth_cropping) parts.push(t("st.cropInfo", { pct: Math.round(stInfo.kept_percent) }));
  $("stText").textContent = parts.join(", ");
  $("stStraight").hidden = !stInfo.worth_straightening || stApplied;
  $("stCrop").hidden = !stInfo.worth_cropping;
  $("stUndo").hidden = !stApplied;
  $("straightenBar").hidden = false;
}
async function sourceChanged(size) {
  resetFaces(); renderFaceInfo();
  app.overlay.width = size[0]; app.overlay.height = size[1]; app.overlay.getContext("2d").clearRect(0, 0, 1e5, 1e5);
  after.bmp = null; await reloadOriginal(); scheduleRender(0); syncQueueEntry();
}
async function doStraighten() {
  if (!stInfo || stApplied) return;
  const size = await invoke("apply_straighten", { angle: stInfo.angle });
  stApplied = true; await sourceChanged(size); showStraightenBar();
}
async function checkStraighten() {
  hideStraightenBar(); stApplied = false;
  if (!app.prefs.autoStraightenCheck) return;
  if (skipStraightenOnce) { skipStraightenOnce = false; return; }
  let info = null;
  try { info = await invoke("detect_straighten"); } catch { return; }
  if (!info) return;
  stInfo = info;
  if (info.worth_straightening && app.prefs.autoStraightenApply) await doStraighten(); else showStraightenBar();
}
$("stStraight").onclick = async () => { await doStraighten(); recognizeFaces(); };
$("stCrop").onclick = async () => {
  if (!stInfo) return;
  if (stInfo.worth_straightening && !stApplied) await doStraighten(); // the crop was computed for the image AFTER straightening
  const size = await invoke("apply_crop", { crop: stInfo.crop });
  await sourceChanged(size); stInfo.worth_cropping = false; showStraightenBar(); recognizeFaces();
};
$("stUndo").onclick = () => { skipStraightenOnce = true; hideStraightenBar(); openFile(app.files.find((f) => f.path === app.cur.path)); };
$("stClose").onclick = hideStraightenBar;

async function openFile(f) {
  if (!f) return;
  setBusy(true); $("status").textContent = t("status.loading", { name: f.name });
  try {
    const o = await invoke("open_image", { path: f.path });
    app.cur = { path: f.path, name: f.name, ...o }; app.rotation = 0;
    resetFaces(); app.peopleTouched = false; app.personQuery = $("trSearch").value = ""; app.showAll = false; $("photoYear").value = "";
    if (!app.prefs.keepPeople) { app.chosen.clear(); if (app.link?.ok) renderPeople(); }
    renderFaceInfo();
    $("fileTitle").textContent = `${f.name} — ${o.width}×${o.height}`;
    $("vEmpty").hidden = true;
    app.overlay.width = o.preview_width; app.overlay.height = o.preview_height; app.overlay.getContext("2d").clearRect(0, 0, 1e5, 1e5);
    await reloadOriginal();
    renderFiles();
    $("status").textContent = `${f.name} — ${o.width}×${o.height}`;
    scheduleRender(0);
    const queued = app.queue.find((q) => samePath(q.source_file, f.path));
    if (queued) await restoreFromQueue(queued); else await checkStraighten();
    refreshQueueButton();
    recognizeFaces();
  } catch (e) { toast(String(e), true); setBusy(false); }
}
async function reloadOriginal() {
  const buf = await invoke("original_preview");
  app.beforeBmp = await createImageBitmap(new Blob([buf], { type: "image/jpeg" }));
  before.setBitmap(app.beforeBmp);
  if (!after.bmp || after.bmp.width !== app.beforeBmp.width) after.setBitmap(app.beforeBmp);
}
function step(d) {
  if (!app.files.length) return;
  const i = app.cur ? app.files.findIndex((f) => f.path === app.cur.path) : -1;
  const n = Math.max(0, Math.min(app.files.length - 1, i + d));
  if (n !== i) openFile(app.files[n]);
}
$("btnPrev").onclick = () => step(-1); $("btnNext").onclick = () => step(1);
async function rotate(d) {
  if (!app.cur) return;
  app.rotation = await invoke("rotate", { delta: d });
  resetFaces(); renderFaceInfo();
  const o = await invoke("original_preview"); app.beforeBmp = await createImageBitmap(new Blob([o], { type: "image/jpeg" }));
  after.bmp = null; before.setBitmap(app.beforeBmp); after.setBitmap(app.beforeBmp);
  try { await refreshOverlay(); } catch { /* no brush */ }
  scheduleRender(0); syncQueueEntry(); if (!restoring) recognizeFaces();
}
$("btnRotL").onclick = () => rotate(-90); $("btnRotR").onclick = () => rotate(90);
$("btnFit").onclick = () => { before.fit(); after.fit(); };
$("btn100").onclick = () => before.setZoom100();
$("chkSync").onchange = (e) => { app.prefs.syncViews = e.target.checked; savePrefs(); };
$("chkFull").onchange = (e) => { app.prefs.fullPreview = e.target.checked; savePrefs(); scheduleRender(0); };
const hold = $("btnHold");
hold.addEventListener("pointerdown", () => { after.hold = app.beforeBmp; after.draw(); });
for (const ev of ["pointerup", "pointerleave", "pointercancel"]) hold.addEventListener(ev, () => { if (after.hold) { after.hold = null; after.draw(); } });
