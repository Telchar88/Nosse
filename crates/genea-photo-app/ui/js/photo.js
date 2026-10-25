"use strict";
// Genea Foto — interfejs. Przetwarzanie obrazu robi Rust (genea-photo-core); tu: lista plików, dwa podglądy
// (przed/po) z powiększaniem i przesuwaniem, suwaki, pędzel, zapis i obróbka wsadowa.

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

// ---------- komunikaty i okna ----------
let toastTimer;
function toast(msg, isErr) {
  const el = $("toast");
  el.textContent = msg; el.className = isErr ? "err" : ""; el.style.display = "block";
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (el.style.display = "none"), isErr ? 7000 : 3500);
}
const dialogStack = [];
function openDialog({ title, bodyHtml, wide, cls, buttons, onOpen, noClose }) {
  return new Promise((resolve) => {
    const ov = document.createElement("div");
    ov.className = "overlay";
    ov.innerHTML = `<div class="dialog ${wide ? "wide" : ""} ${cls || ""}" role="dialog" aria-modal="true">
      <h3><span>${esc(title)}</span>${noClose ? "" : `<button type="button" class="x" aria-label="${esc(t("close"))}" title="${esc(t("close"))}">×</button>`}</h3><div class="body" style="padding:0 20px 12px">${bodyHtml}</div><div class="actions"></div></div>`;
    const actions = ov.querySelector(".actions");
    const close = (v) => { document.removeEventListener("keydown", onKey, true); dialogStack.splice(dialogStack.indexOf(ov), 1); ov.remove(); resolve(v); };
    const onKey = (e) => { if (e.key === "Escape" && !noClose && dialogStack[dialogStack.length - 1] === ov) { e.stopPropagation(); close(null); } };
    dialogStack.push(ov);
    document.addEventListener("keydown", onKey, true);
    ov.querySelector(".x")?.addEventListener("click", () => close(null));
    ov.__close = close;
    for (const b of buttons || []) {
      const el = document.createElement("button");
      el.textContent = b.label; if (b.cls) el.className = b.cls; el.dataset.id = b.id;
      el.onclick = async () => {
        const v = b.collect ? b.collect(ov) : b.id;
        if (v === undefined) return;
        if (b.action) { try { await b.action(v, ov); } catch { return; } }
        if (!b.keepOpen) close(v);
      };
      actions.appendChild(el);
    }
    document.body.appendChild(ov);
    onOpen && onOpen(ov);
    ov.querySelector("input:not([type=checkbox]), select, textarea")?.focus();
  });
}
const askConfirm = (title, text, okLabel = t("yes"), danger = false) => openDialog({
  title, bodyHtml: `<p>${text}</p>`,
  buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: okLabel, cls: danger ? "primary danger" : "primary" }],
}).then((v) => v === "ok");
const askText = (title, label, value = "") => openDialog({
  title, bodyHtml: `<div class="field"><label>${esc(label)}</label><input id="dlgText" value="${esc(value)}"></div>`,
  buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: "OK", cls: "primary", collect: (ov) => ov.querySelector("#dlgText").value.trim() || undefined }],
  onOpen: (ov) => ov.querySelector("#dlgText").addEventListener("keydown", (e) => { if (e.key === "Enter") ov.querySelector('[data-id="ok"]').click(); }),
}).then((v) => (v === null || v === "no" ? null : v));

// menu podręczne
let menuEl = null;
function closeMenu() { menuEl?.remove(); menuEl = null; }
function popup(x, y, items) {
  closeMenu();
  menuEl = document.createElement("div"); menuEl.className = "rd-menu";
  menuEl.innerHTML = items.map((it, i) => it === null ? "<hr>" : `<div class="rd-mi ${it.disabled ? "off" : ""}" data-i="${i}"><span class="tick">${it.checked ? "✓" : ""}</span>${esc(it.label)}</div>`).join("");
  menuEl.style.left = Math.min(x, window.innerWidth - 260) + "px"; menuEl.style.top = Math.min(y, window.innerHeight - 32 * items.length - 20) + "px";
  menuEl.addEventListener("click", (e) => { const el = e.target.closest(".rd-mi"); if (!el || el.classList.contains("off")) return; const it = items[+el.dataset.i]; closeMenu(); it.run(); });
  document.body.appendChild(menuEl);
  setTimeout(() => document.addEventListener("pointerdown", function once(ev) { if (!menuEl?.contains(ev.target)) closeMenu(); document.removeEventListener("pointerdown", once, true); }, true), 0);
}

// ---------- stan ----------
const SLIDERS = [
  { group: "g.image", items: [["brightness", -100, 100], ["contrast", -100, 100], ["clarity", 0, 100], ["saturation", -100, 100]] },
  { group: "g.clean", items: [["denoise", 0, 100], ["despeckle", 0, 100], ["crease", 0, 100]] },
  { group: "g.sharp", items: [["sharpen", 0, 100], ["sharpen_radius", 1, 20]] },
];
const BRUSH_MODES = ["Heal", "Smooth", "Lighten", "Darken"];
const DEFAULT_S = { name: "Własne", auto_levels: false, white_balance: false, grayscale: false, brightness: 0, contrast: 0, clarity: 0, saturation: 0, denoise: 0, despeckle: 0, crease: 0, sharpen: 0, sharpen_radius: 5 };
const app = {
  S: { ...DEFAULT_S },
  brush: { size: 14, softness: 40, strength: 100 },
  brushMode: "Heal",
  tool: "sliders",
  files: [], srcDir: "", destDir: "", cur: null, rotation: 0, saved: new Set(),
  presets: [], builtinNames: [],
  prefs: { alsoJpeg: true, addSuffix: false, tiffLzw: true, jpegQuality: 92, syncViews: true, fullPreview: false, skin: "light", autoStraightenCheck: true, autoStraightenApply: true, metaCarry: false, treeId: null, keepPeople: false, treeCopy: false },
  beforeBmp: null, overlay: document.createElement("canvas"),
  faces: [], faceSel: -1, link: null, trees: [], people: [], chosen: new Map(), treeId: null, personQuery: "", sug: null,
};

// ---------- podgląd (płótno z powiększaniem, przesuwaniem i pędzlem) ----------
const MAX_ZOOM = 5;
class Viewer {
  constructor(box, name) {
    this.box = box; this.name = name; this.cv = box.querySelector("canvas"); this.ctx = this.cv.getContext("2d");
    this.bmp = null; this.view = { x: 0, y: 0, z: 1 }; this.fitMode = true; this.partner = null; this.syncing = false; this.hold = null;
    new ResizeObserver(() => { if (this.fitMode) this.fit(); else this.draw(); }).observe(box);
    this.bind();
  }
  get img() { return this.hold || this.bmp; }
  size() { const r = this.box.getBoundingClientRect(); return [r.width, r.height]; }
  minZoom() { const [w, h] = this.size(); return this.img ? Math.min(Math.min(w / this.img.width, h / this.img.height), 1) : 0.05; }
  setBitmap(bmp, keepView) {
    const sameSize = this.bmp && bmp && this.bmp.width === bmp.width && this.bmp.height === bmp.height;
    this.bmp = bmp;
    if (!bmp) { this.draw(); return; }
    if (!sameSize && !keepView) this.fit(); else this.draw();
  }
  fit() {
    if (!this.img) { this.draw(); return; }
    const [w, h] = this.size();
    const z = Math.min(MAX_ZOOM, Math.min(w / this.img.width, h / this.img.height));
    this.view = { z, x: (w - this.img.width * z) / 2, y: (h - this.img.height * z) / 2 };
    this.fitMode = true; this.draw(); this.notify();
  }
  setZoom100() { const [w, h] = this.size(); this.zoomAt(w / 2, h / 2, 1 / this.view.z); }
  zoomAt(px, py, f) {
    if (!this.img) return;
    const z = Math.max(this.minZoom(), Math.min(MAX_ZOOM, this.view.z * f));
    const ix = (px - this.view.x) / this.view.z, iy = (py - this.view.y) / this.view.z;
    this.view = { z, x: px - ix * z, y: py - iy * z };
    this.fitMode = false; this.draw(); this.notify();
  }
  // widok w jednostkach niezależnych od rozdzielczości (środek jako ułamek obrazu, zoom względem szerokości)
  getSync() {
    const [w, h] = this.size();
    return { cx: ((w / 2 - this.view.x) / this.view.z) / this.img.width, cy: ((h / 2 - this.view.y) / this.view.z) / this.img.height, zrel: this.view.z * this.img.width, fit: this.fitMode };
  }
  applySync(s) {
    if (!this.img) return;
    this.syncing = true;
    if (s.fit) { this.fit(); } else {
      const [w, h] = this.size();
      const z = Math.max(this.minZoom(), Math.min(MAX_ZOOM, s.zrel / this.img.width));
      this.view = { z, x: w / 2 - s.cx * this.img.width * z, y: h / 2 - s.cy * this.img.height * z };
      this.fitMode = false; this.draw();
    }
    this.syncing = false;
  }
  notify() {
    document.getElementById("zoomInfo").textContent = this.img ? Math.round(this.view.z * 100) + "%" : "";
    if (this.syncing || !app.prefs.syncViews || !this.partner || !this.img) return;
    this.partner.applySync(this.getSync());
  }
  draw() {
    const dpr = window.devicePixelRatio || 1, [w, h] = this.size();
    if (this.cv.width !== Math.round(w * dpr) || this.cv.height !== Math.round(h * dpr)) { this.cv.width = Math.round(w * dpr); this.cv.height = Math.round(h * dpr); }
    const c = this.ctx; c.setTransform(dpr, 0, 0, dpr, 0, 0); c.clearRect(0, 0, w, h);
    const img = this.img; if (!img) return;
    c.imageSmoothingEnabled = this.view.z < 1.5; c.imageSmoothingQuality = "high";
    c.drawImage(img, this.view.x, this.view.y, img.width * this.view.z, img.height * this.view.z);
    if (app.tool === "tree" && app.faces.length && this.showsFaces()) this.drawFaces(c, img);
    if (app.overlay.width && app.tool === "brush") {
      const sc = img.width / app.overlay.width; // nakładka ma rozmiar podglądu
      c.drawImage(app.overlay, this.view.x, this.view.y, app.overlay.width * sc * this.view.z, app.overlay.height * sc * this.view.z);
    }
  }
  showsFaces() { const w = +($("facesWhere")?.value ?? 2); return w === 2 || (w === 0 && this.name === "before") || (w === 1 && this.name === "after"); }
  faceScale(img) { return img.width / (app.cur?.preview_width || img.width); }
  drawFaces(c, img) {
    const sc = this.faceScale(img) * this.view.z;
    app.faces.forEach((f, i) => {
      const x = this.view.x + f.x * sc, y = this.view.y + f.y * sc, w = f.w * sc, h = f.h * sc;
      c.lineWidth = i === app.faceSel ? 3 : 2;
      c.strokeStyle = i === app.faceSel ? "#ffd400" : f.person ? "#3cc45a" : "#ff8c1a";
      c.strokeRect(x, y, w, h);
      if (f.person) {
        c.font = "600 13px system-ui"; const tw = c.measureText(f.person).width + 8;
        c.fillStyle = "rgba(0,0,0,.65)"; c.fillRect(x, y - 19, tw, 18);
        c.fillStyle = "#fff"; c.fillText(f.person, x + 4, y - 5);
      }
    });
  }
  faceAt(px, py) {
    if (!this.img) return -1;
    const sc = this.faceScale(this.img) * this.view.z;
    let best = -1, bestArea = Infinity;
    app.faces.forEach((f, i) => {
      const x = this.view.x + f.x * sc, y = this.view.y + f.y * sc, w = f.w * sc, h = f.h * sc;
      if (px >= x && px <= x + w && py >= y && py <= y + h && w * h < bestArea) { best = i; bestArea = w * h; }
    });
    return best;
  }
  toImg(px, py) { const sc = this.img.width / (app.overlay.width || this.img.width); return [((px - this.view.x) / this.view.z) / sc, ((py - this.view.y) / this.view.z) / sc]; }
  bind() {
    const box = this.box; let drag = null;
    const pos = (e) => { const r = box.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
    box.addEventListener("wheel", (e) => { if (!this.img) return; e.preventDefault(); const [x, y] = pos(e); this.zoomAt(x, y, e.deltaY < 0 ? 1.15 : 1 / 1.15); }, { passive: false });
    box.addEventListener("contextmenu", (e) => e.preventDefault());
    box.addEventListener("pointerdown", (e) => {
      if (!this.img) return; const [x, y] = pos(e);
      if (app.tool === "tree" && e.button === 0) { const fi = this.faceAt(x, y); if (fi >= 0) { selectFace(fi); return; } }
      const painting = app.tool === "brush" && (e.button === 0 || e.button === 2);
      if (painting) drag = { kind: "paint", erase: e.button === 2, pts: [this.toImg(x, y)] };
      else if (e.button === 0 || e.button === 1) drag = { kind: "pan", sx: x, sy: y, ox: this.view.x, oy: this.view.y };
      else return;
      try { box.setPointerCapture(e.pointerId); } catch { /* zdarzenie syntetyczne */ }
      if (drag.kind === "paint") { paintLive(drag.pts, drag.erase); this.draw(); partnerDraw(this); }
    });
    box.addEventListener("pointermove", (e) => {
      const [x, y] = pos(e);
      if (!drag) { if (app.tool === "brush") this.cursor(x, y); return; }
      if (drag.kind === "pan") { this.view.x = drag.ox + x - drag.sx; this.view.y = drag.oy + y - drag.sy; this.fitMode = false; this.draw(); this.notify(); }
      else { const p = this.toImg(x, y); drag.pts.push(p); paintLive(drag.pts.slice(-2), drag.erase); this.draw(); partnerDraw(this); this.cursor(x, y); }
    });
    box.addEventListener("pointerup", async () => { const d = drag; drag = null; if (d && d.kind === "paint") await commitStroke(d.pts, d.erase); });
    box.addEventListener("pointerleave", () => { if (!drag) this.draw(); });
  }
  cursor(x, y) {
    this.draw();
    const r = app.brush.size * this.view.z * (this.img.width / (app.overlay.width || this.img.width));
    const c = this.ctx; c.beginPath(); c.arc(x, y, r, 0, Math.PI * 2); c.strokeStyle = "#fff"; c.lineWidth = 1.5; c.stroke(); c.strokeStyle = "#000"; c.lineWidth = .5; c.stroke();
  }
}
const before = new Viewer($("vBefore"), "before"), after = new Viewer($("vAfter"), "after");
before.partner = after; after.partner = before;
function partnerDraw(v) { (v === before ? after : before).draw(); }

// ---------- pędzel: nakładka i zapis pociągnięć ----------
const TINT = { Heal: "230,60,60", Smooth: "60,140,230", Lighten: "235,200,60", Darken: "150,90,220" };
function paintLive(pts, erase) {
  const c = app.overlay.getContext("2d"); if (!pts.length) return;
  c.save();
  if (erase) c.globalCompositeOperation = "destination-out"; else c.fillStyle = `rgba(${TINT[app.brushMode]},.5)`;
  const r = app.brush.size, step = Math.max(1, r / 3);
  let last = null;
  for (const [x, y] of pts) {
    const n = last ? Math.max(1, Math.ceil(Math.hypot(x - last[0], y - last[1]) / step)) : 1;
    for (let i = 1; i <= n; i++) {
      const px = last ? last[0] + (x - last[0]) * i / n : x, py = last ? last[1] + (y - last[1]) * i / n : y;
      c.beginPath(); c.arc(px, py, r, 0, Math.PI * 2); c.fill();
    }
    last = [x, y];
  }
  c.restore();
}
async function commitStroke(pts, erase) {
  try {
    await invoke("brush_stroke", { stroke: { mode: app.brushMode, points: pts, radius: app.brush.size, erase } });
    await refreshOverlay(); scheduleRender(0);
  } catch (e) { toast(String(e), true); }
}
async function refreshOverlay() {
  const buf = await invoke("brush_overlay");
  const bmp = await createImageBitmap(new Blob([buf], { type: "image/png" }));
  app.overlay.width = bmp.width; app.overlay.height = bmp.height;
  app.overlay.getContext("2d").drawImage(bmp, 0, 0);
  before.draw(); after.draw();
}

// ---------- przeliczanie podglądu ----------
let renderSeq = 0, renderTimer = null;
function isNeutral(s) {
  return !s.auto_levels && !s.white_balance && !s.grayscale && !s.brightness && !s.contrast && !s.clarity && !s.saturation && !s.denoise && !s.despeckle && !s.crease && !s.sharpen;
}
function scheduleRender(delay = 300) { clearTimeout(renderTimer); renderTimer = setTimeout(renderNow, delay); }
async function renderNow() {
  if (!app.cur) return;
  const seq = ++renderSeq;
  let hasBrush = false; try { hasBrush = await invoke("brush_has_marks"); } catch { /* brak sesji */ }
  if (isNeutral(app.S) && !hasBrush && !app.prefs.fullPreview) { after.setBitmap(app.beforeBmp, true); setBusy(false); return; }
  setBusy(true);
  try {
    const buf = await invoke("render", { settings: app.S, brush: app.brush, fullRes: app.prefs.fullPreview });
    if (seq !== renderSeq) return;
    after.setBitmap(await createImageBitmap(new Blob([buf], { type: "image/jpeg" })), true);
  } catch (e) { if (!String(e).includes("anulowano")) toast(String(e), true); }
  finally { if (seq === renderSeq) setBusy(false); }
}
const setBusy = (b) => { $("busy").hidden = !b; };

// ---------- pliki ----------
function renderFiles() {
  const ul = $("files");
  ul.innerHTML = app.files.length
    ? app.files.map((f, i) => `<li data-i="${i}" data-p="${esc(f.path)}" class="${app.cur && app.cur.path === f.path ? "sel" : ""}"><img class="th" alt=""><span class="nm" title="${esc(f.name)}">${esc(f.name)}</span><span class="st">${app.saved.has(f.path) ? "✓" : ""}</span></li>`).join("")
    : `<li class="empty">${esc(t("files.none"))}</li>`;
  ul.querySelector("li.sel")?.scrollIntoView({ block: "nearest" });
  observeThumbs(); setTimeout(thumbFallback, 500);
}
$("files").addEventListener("scroll", () => { clearTimeout(thumbFallback.t); thumbFallback.t = setTimeout(thumbFallback, 200); });
// Miniatury: ładowane dopiero, gdy wiersz wchodzi w widok; po dwie naraz (dekodowanie dużych skanów jest kosztowne).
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
// zapas: gdy przeglądarka nie dostarcza zdarzeń widoczności (okno w tle), ładujemy wiersze widoczne w liście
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
$("stStraight").onclick = doStraighten;
$("stCrop").onclick = async () => {
  if (!stInfo) return;
  if (stInfo.worth_straightening && !stApplied) await doStraighten(); // kadr liczono dla obrazu PO wyprostowaniu
  const size = await invoke("apply_crop", { crop: stInfo.crop });
  await sourceChanged(size); stInfo.worth_cropping = false; showStraightenBar();
};
$("stUndo").onclick = () => { skipStraightenOnce = true; hideStraightenBar(); openFile(app.files.find((f) => f.path === app.cur.path)); };
$("stClose").onclick = hideStraightenBar;

async function openFile(f) {
  if (!f) return;
  setBusy(true); $("status").textContent = t("status.loading", { name: f.name });
  try {
    const o = await invoke("open_image", { path: f.path });
    app.cur = { path: f.path, name: f.name, ...o }; app.rotation = 0;
    app.faces = []; app.faceSel = -1; app.sug = null; $("faceSug").innerHTML = ""; $("photoYear").value = "";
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
  app.faces = []; app.faceSel = -1; renderFaceInfo();
  const o = await invoke("original_preview"); app.beforeBmp = await createImageBitmap(new Blob([o], { type: "image/jpeg" }));
  after.bmp = null; before.setBitmap(app.beforeBmp); after.setBitmap(app.beforeBmp);
  try { await refreshOverlay(); } catch { /* brak pędzla */ }
  scheduleRender(0); syncQueueEntry();
}
$("btnRotL").onclick = () => rotate(-90); $("btnRotR").onclick = () => rotate(90);
$("btnFit").onclick = () => { before.fit(); after.fit(); };
$("btn100").onclick = () => before.setZoom100();
$("chkSync").onchange = (e) => { app.prefs.syncViews = e.target.checked; savePrefs(); };
$("chkFull").onchange = (e) => { app.prefs.fullPreview = e.target.checked; savePrefs(); scheduleRender(0); };
const hold = $("btnHold");
hold.addEventListener("pointerdown", () => { after.hold = app.beforeBmp; after.draw(); });
for (const ev of ["pointerup", "pointerleave", "pointercancel"]) hold.addEventListener(ev, () => { if (after.hold) { after.hold = null; after.draw(); } });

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
  const sel = $("presetSel"); if (sel.value !== "") { app.S.name = "Własne"; sel.value = ""; }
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

// ---------- zakładki narzędzi i panel pędzla ----------
function showTool(tool) {
  app.tool = tool;
  document.querySelectorAll("#toolTabs button").forEach((b) => b.classList.toggle("on", b.dataset.tool === tool));
  $("panelSliders").hidden = tool !== "sliders"; $("panelBrush").hidden = tool !== "brush"; $("panelTree").hidden = tool !== "tree"; $("panelQueue").hidden = tool !== "queue";
  if (tool === "tree") ensureLink(false).catch((e) => toast(String(e), true));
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

// ---------- zapis i obróbka wsadowa ----------
const saveOptions = () => ({ dest_dir: app.destDir, add_suffix: app.prefs.addSuffix, also_jpeg: app.prefs.alsoJpeg, jpeg_quality: app.prefs.jpegQuality, tiff_lzw: app.prefs.tiffLzw });
const norm = (p) => String(p).replace(/[\\/]+$/, "").replace(/\//g, "\\").toLowerCase();
async function ensureDest() {
  if (!app.destDir) { const d = await pickDir("dir.dest"); if (!d) return false; app.destDir = d; $("destDir").value = d; savePrefs(); }
  return true;
}
async function warnOverwrite() {
  if (app.prefs.addSuffix || norm(app.destDir) !== norm(app.srcDir)) return true;
  return askConfirm(t("save.overwriteTitle"), esc(t("save.overwriteAsk")), t("save.overwriteGo"), true);
}
$("btnSave").onclick = async () => {
  if (!app.cur) { toast(t("save.noFile"), true); return; }
  if (!(await ensureDest()) || !(await warnOverwrite())) return;
  setBusy(true); $("status").textContent = t("save.working");
  try {
    const copy = app.link?.ok && $("optTreeCopy").checked;
    const tree = copy ? { tree_id: app.treeId, person_ids: [...app.chosen.keys()], copy_what: $("optTreeWhat").value, kind: $("optTreeKind").value } : null;
    const r = await invoke("save_current", { settings: app.S, brush: app.brush, options: saveOptions(), tree });
    app.saved.add(app.cur.path); renderFiles();
    if (r.tree?.conflicts?.length) await resolveConflicts(r.tree, tree);
    const treeNote = r.tree ? " " + t("tr.saved", { c: r.tree.copied, a: r.tree.already, m: r.tree.marks }) + (r.tree.failed.length ? " " + t("tr.failed", { n: r.tree.failed.length }) : "") : "";
    toast(t("save.done", { n: r.files.length, list: r.files.map((f) => f.split(/[\\/]/).pop()).join(", ") }) + treeNote, !!r.tree?.failed.length);
    $("status").textContent = t("save.done", { n: r.files.length, list: r.files[0] });
  } catch (e) { toast(String(e), true); } finally { setBusy(false); }
};
// Plik o tej samej nazwie, ale innej treści u osoby: pytamy RAZ dla wszystkich takich osób (nadpisz / zachowaj oba / pomiń).
async function resolveConflicts(rep, tree) {
  const list = rep.conflicts.map((c) => `<li>${esc(c.label)}</li>`).join("");
  const name = rep.file.split(/[\\/]/).pop();
  const policy = await openDialog({
    title: t("cf.title"), noClose: true,
    bodyHtml: `<p>${t("cf.ask", { name: esc(name) })}</p><ul class="cflist">${list}</ul><p class="hint">${esc(t("cf.hint"))}</p>`,
    buttons: [{ id: "overwrite", label: t("cf.overwrite"), cls: "primary" }, { id: "keep", label: t("cf.keep") }, { id: "skip", label: t("cf.skip") }],
  });
  try {
    const r = await invoke("resolve_conflicts", { file: rep.file, personIds: rep.conflicts.map((c) => c.person_id), treeId: tree.tree_id, kind: tree.kind, tags: rep.tags, policy });
    rep.copied += r.copied; rep.already += r.already; rep.failed.push(...r.failed);
  } catch (e) { toast(String(e), true); }
}

// Wspólne okno postępu dla „cały katalog” i „kolejka”: `start` uruchamia pracę w tle, a zdarzenia batch-progress/batch-done sterują oknem.
async function runWithProgress(titleKey, start) {
  const ev = window.__TAURI__.event;
  const unlisten = [];
  let finish;
  const done = new Promise((r) => (finish = r));
  const dlg = openDialog({
    title: t(titleKey), noClose: true,
    bodyHtml: `<div class="progress"><div id="bBar"></div></div><p id="bText" class="hint">…</p><p id="bErr" class="hint" style="color:var(--danger)"></p>`,
    buttons: [{ id: "cancel", label: t("cancel"), keepOpen: true, action: () => invoke("batch_cancel") }],
    onOpen: (ov) => {
      let errs = 0;
      ev.listen("batch-progress", (e) => {
        const p = e.payload; ov.querySelector("#bBar").style.width = (100 * p.index / p.total) + "%";
        ov.querySelector("#bText").textContent = t("batch.progress", { i: p.index, n: p.total, name: p.path.split(/[\\/]/).pop() });
        if (p.ok) app.saved.add(p.path); else { errs++; ov.querySelector("#bErr").textContent = t("batch.errors", { n: errs }) + " " + p.message; }
      }).then((u) => unlisten.push(u));
      ev.listen("batch-done", (e) => { ov.__close(e.payload); finish(e.payload); }).then((u) => unlisten.push(u));
    },
  });
  try { await start(); } catch (e) { toast(String(e), true); dialogStack.slice().forEach((o) => o.__close?.(null)); finish({ total: 0, failed: 0, cancelled: true }); }
  const r = await done; await dlg; unlisten.forEach((u) => u()); renderFiles();
  toast(t(r.cancelled ? "batch.cancelled" : "batch.finished", { n: r.total, failed: r.failed }), r.failed > 0);
  return r;
}
$("btnBatch").onclick = async () => {
  if (!app.files.length) { toast(t("save.noFiles"), true); return; }
  if (isNeutral(app.S)) { toast(t("save.neutral"), true); return; }
  if (!(await ensureDest()) || !(await warnOverwrite())) return;
  const rotNote = app.rotation ? " " + t("batch.rotation", { deg: app.rotation }) : "";
  if (!(await askConfirm(t("batch.title"), esc(t("batch.ask", { n: app.files.length, dir: app.destDir })) + esc(rotNote), t("batch.go")))) return;
  const jobs = app.files.map((f) => ({ path: f.path, settings: app.S, rotation: app.rotation }));
  await runWithProgress("batch.title", () => invoke("batch_start", { jobs, options: saveOptions() }));
};

// ---------- kolejka (ustawienia każdego zdjęcia osobno, przetwarzanie razem) ----------
app.queue = []; app.queuedPaths = new Set(); let restoring = false, qSyncTimer = null;
const samePath = (a, b) => String(a).toLowerCase() === String(b).toLowerCase();
const inQueue = (path) => app.queue.some((q) => samePath(q.source_file, path));
async function loadQueue() { app.queue = await invoke("queue_list").catch(() => []); renderQueue(); refreshQueueButton(); }
function refreshQueueButton() { $("btnQueue").textContent = app.cur && inQueue(app.cur.path) ? t("q.update") : t("q.add"); }
function describeQ(q) {
  const p = [];
  if (q.settings.name && q.settings.name !== "Własne") p.push(q.settings.name);
  if (q.rotation) p.push(t("q.rot", { deg: q.rotation }));
  if (Math.abs(q.angle) >= 0.05) p.push(t("q.straight", { deg: q.angle.toFixed(1) }));
  if (q.crop) p.push(t("q.crop"));
  if (q.people.length) p.push(t("q.people", { n: q.people.length }));
  return p.length ? p.join(", ") : t("q.custom");
}
function renderQueue() {
  $("qBody").innerHTML = app.queue.length
    ? app.queue.map((q) => `<tr data-p="${esc(q.source_file)}"><td style="width:26px"><input type="checkbox"></td><td><b>${esc(q.source_file.split(/[\\/]/).pop())}</b><div class="hint">${esc(describeQ(q))}</div></td></tr>`).join("")
    : `<tr><td class="hint">${esc(t("q.empty"))}</td></tr>`;
  $("qInfo").textContent = app.queue.length ? t("q.count", { n: app.queue.length }) : "";
}
async function buildQueueItem() {
  const ops = await invoke("applied_source_ops");
  const meta = await invoke("get_meta_edit").catch(() => null);
  return {
    source_file: app.cur.path, settings: { ...app.S }, rotation: app.rotation, angle: ops[0], crop: ops[1] ?? null,
    people: [...app.chosen.values()].map((p) => ({ id: p.id, tag: p.tag })), meta,
    copy_to_tree: !!(app.link?.ok && $("optTreeCopy").checked), tree_id: app.treeId, copy_what: $("optTreeWhat").value, kind: $("optTreeKind").value,
  };
}
async function queueAdd(silent) {
  if (!app.cur) { toast(t("save.noFile"), true); return; }
  try { await invoke("queue_put", { item: await buildQueueItem() }); }
  catch (e) {
    if (String(e) === "brush") {
      if (silent) return;
      if (await askConfirm(t("q.brushTitle"), esc(t("q.brushAsk")), t("q.brushGo"))) $("btnSave").click();
    } else toast(String(e), true);
    return;
  }
  await loadQueue();
  if (!silent) toast(t("q.added", { name: app.cur.name }));
}
$("btnQueue").onclick = () => queueAdd(false);
// każda zmiana ustawień zdjęcia będącego w kolejce aktualizuje wpis (inaczej wsad po cichu wyprodukowałby starą wersję)
function syncQueueEntry() {
  if (restoring || !app.cur || !inQueue(app.cur.path)) return;
  clearTimeout(qSyncTimer); qSyncTimer = setTimeout(() => queueAdd(true), 600);
}
async function restoreFromQueue(q) {
  restoring = true;
  try {
    app.S = { ...DEFAULT_S, ...q.settings }; syncControls(); drawPresets(app.presets.some((p) => p.name === q.settings.name) ? q.settings.name : "");
    skipStraightenOnce = true; // decyzja o prostowaniu zapadła i jest zapamiętana
    let size = null;
    if (q.angle) size = await invoke("apply_straighten", { angle: q.angle });
    if (q.crop) size = await invoke("apply_crop", { crop: q.crop });
    if (size) await sourceChanged(size);
    if (q.rotation) await rotate(q.rotation);
    app.chosen.clear(); for (const p of q.people) app.chosen.set(p.id, { id: p.id, tag: p.tag, label: p.tag });
    pushTags(); if (app.link?.ok) renderPeople();
    if (q.meta) await invoke("set_photo_meta", { meta: q.meta });
    stApplied = !!q.angle; hideStraightenBar();
  } finally { restoring = false; }
  toast(t("q.restored"));
}
$("qBody").addEventListener("dblclick", (e) => { const tr = e.target.closest("tr[data-p]"); if (tr) openFile(app.files.find((f) => samePath(f.path, tr.dataset.p)) ?? { path: tr.dataset.p, name: tr.dataset.p.split(/[\\/]/).pop() }); });
$("btnQRemove").onclick = async () => {
  const paths = [...document.querySelectorAll("#qBody tr[data-p]")].filter((tr) => tr.querySelector("input").checked).map((tr) => tr.dataset.p);
  if (!paths.length) { toast(t("q.none"), true); return; }
  await invoke("queue_remove", { paths }); await loadQueue();
};
$("btnQRun").onclick = async () => {
  if (!app.queue.length) { toast(t("q.empty"), true); return; }
  if (!(await ensureDest()) || !(await warnOverwrite())) return;
  if (!(await askConfirm(t("q.title"), esc(t("q.ask", { n: app.queue.length, dir: app.destDir })), t("batch.go")))) return;
  await runWithProgress("q.title", () => invoke("queue_run", { options: saveOptions() }));
  await loadQueue();
};
// ---------- opis zdjęcia (metadane EXIF zapisywane do wyniku) ----------
const META_FIELDS = [["title", "meta.title"], ["description", "meta.description"], ["keywords", "meta.keywords"], ["place", "meta.place"], ["author", "meta.author"], ["date_text", "meta.date"], ["comment", "meta.comment"]];
app.lastMeta = null;
async function metaDialog() {
  if (!app.cur) { toast(t("save.noFile"), true); return; }
  let m = await invoke("get_photo_meta").catch(() => ({}));
  const empty = META_FIELDS.every(([k]) => !m[k]);
  if (empty && app.prefs.metaCarry && app.lastMeta) m = { ...app.lastMeta };
  const r = await askMeta(m);
  if (!r) return;
  await invoke("set_photo_meta", { meta: r }); app.lastMeta = r; savePrefs(); syncQueueEntry();
  toast(t("meta.saved"));
}
// Formularz opisu zdjęcia (też dla skanowania): zwraca pola albo null.
async function askMeta(m) {
  const body = `<div class="grid">${META_FIELDS.map(([k, lb]) => `<div class="${k === "comment" ? "full" : ""}"><label>${esc(t(lb))}</label>${k === "comment" ? `<textarea data-k="${k}" rows="3"></textarea>` : `<input data-k="${k}">`}</div>`).join("")}
    <div class="full"><label class="chk"><input type="checkbox" id="metaCarry"> <span>${esc(t("meta.carry"))}</span></label></div></div><p class="hint">${esc(t("meta.hint"))}</p>`;
  const r = await openDialog({
    title: t("meta.title.dlg"), wide: true, bodyHtml: body,
    onOpen: (ov) => { META_FIELDS.forEach(([k]) => (ov.querySelector(`[data-k="${k}"]`).value = m[k] ?? "")); ov.querySelector("#metaCarry").checked = app.prefs.metaCarry; },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: "OK", cls: "primary", collect: (ov) => {
      const v = {}; META_FIELDS.forEach(([k]) => (v[k] = ov.querySelector(`[data-k="${k}"]`).value.trim())); v.carry = ov.querySelector("#metaCarry").checked; return v; } }],
  });
  if (!r || r === "no") return null;
  app.prefs.metaCarry = r.carry; delete r.carry;
  return r;
}
$("btnMeta").onclick = metaDialog;

// ---------- pełny ekran wyniku i „Zapisz jako…” ----------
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
// Zeskanowany plik trafia PROSTO do katalogu źródłowego, lista plików odświeża się od razu, a po zamknięciu okna ostatni skan jest otwierany.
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
        try { const max = await invoke("scan_max_dpi", { deviceId: id }); [...q("scDpi").options].forEach((o) => (o.disabled = +o.value > max)); if (+q("scDpi").value > max) q("scDpi").value = [...q("scDpi").options].filter((o) => !o.disabled).pop()?.value ?? 300; } catch { /* sterownik nie podał maksimum */ }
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
          if (r.path) { scanned.push(r.path); info(t("scan.saved", { name: r.path.split(/[\\/]/).pop() })); await loadDir(app.srcDir); }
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

// ---------- menu, skórki, język, pomoc ----------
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
async function showAbout() {
  const inf = await invoke("info").catch(() => ({ version: "?" }));
  await openDialog({ title: t("help.about"), bodyHtml: `<div class="about"><img class="runes" src="img/telchar_runes.png" alt=""><div class="name">Genea Foto</div><div class="ver">${esc(t("about.version", { v: inf.version }))}</div><p>${esc(t("about.text"))}</p></div>`, buttons: [{ id: "ok", label: t("close"), cls: "primary" }] });
}

// ---------- panel „Drzewo”: osoby, twarze, kopiowanie do folderów osób ----------
// Miękkie polskie litery jak w Genei: litera bazowa pasuje do bazowej i ogonkowej, ogonkowa tylko do siebie.
const baseChar = (c) => c.toLowerCase().replace("ł", "l").normalize("NFD").replace(/[\u0300-\u036f]/g, "");
function matchesPrefix(text, prefix) {
  if (!prefix) return true;
  const tt = Array.from(String(text).toLowerCase()), p = Array.from(prefix.toLowerCase());
  return tt.length >= p.length && p.every((pc, i) => (baseChar(pc) === pc ? baseChar(tt[i]) === pc : tt[i] === pc));
}
async function ensureLink(force) {
  if (app.link?.ok && !force) return true;
  const st = await invoke("link_open");
  app.link = st;
  $("linkStatus").innerHTML = st.ok ? (st.models ? "" : esc(t("tr.noModels"))) : `${esc(st.message)} <button id="btnRelink">${esc(t("tr.retry"))}</button>`;
  $("btnRelink")?.addEventListener("click", () => ensureLink(true));
  $("linkBody").hidden = !st.ok; $("treeCopyBox").hidden = !st.ok;
  if (!st.ok) return false;
  if (st.db_newer && !app.dbNewerShown) { app.dbNewerShown = true; toast(t("up.dbNewer", { what: st.db_newer }) + " " + t("up.dbNewerHint"), true); }
  app.trees = st.trees;
  $("trSel").innerHTML = st.trees.map((tr) => `<option value="${tr.id}">${esc(tr.name)}</option>`).join("");
  app.treeId = st.trees.find((tr) => tr.id === app.prefs.treeId)?.id ?? st.trees[0]?.id ?? null;
  $("trSel").value = app.treeId ?? "";
  await loadPeople();
  return true;
}
async function loadPeople() { app.people = app.treeId ? await invoke("link_persons", { treeId: app.treeId }) : []; renderPeople(); }
function renderPeople() {
  const q = app.personQuery.trim();
  const shown = app.people.filter((p) => !q || matchesPrefix(p.last_name, q) || matchesPrefix(p.maiden_name, q) || app.chosen.has(p.id)).slice(0, 400);
  $("trPeople").innerHTML = shown.map((p) => `<tr data-id="${p.id}"><td style="width:26px"><input type="checkbox" ${app.chosen.has(p.id) ? "checked" : ""}></td><td>${esc(p.label)}</td></tr>`).join("") || `<tr><td class="hint">${esc(t("tr.nobody"))}</td></tr>`;
  $("trChosen").textContent = app.chosen.size ? t("tr.chosen", { list: [...app.chosen.values()].map((p) => p.tag).join("; ") }) : t("tr.chosenNone");
}
function pushTags() { invoke("set_people_tags", { names: app.chosen.size ? [...app.chosen.values()].map((p) => p.tag) : null }).catch(() => {}); syncQueueEntry(); }
$("trSel").onchange = async (e) => { app.treeId = e.target.value; app.prefs.treeId = app.treeId; savePrefs(); await loadPeople(); };
$("trSearch").oninput = (e) => { app.personQuery = e.target.value; renderPeople(); };
$("facesWhere").onchange = () => { before.draw(); after.draw(); };
$("trPeople").addEventListener("click", async (e) => {
  const tr = e.target.closest("tr[data-id]"); if (!tr) return;
  const p = app.people.find((x) => x.id === tr.dataset.id) ?? app.chosen.get(tr.dataset.id); if (!p) return;
  const on = !app.chosen.has(p.id);
  if (on) {
    app.chosen.set(p.id, p);
    if (app.faceSel >= 0 && !app.faces[app.faceSel].person_id) await assignFace(app.faceSel, p);
  } else {
    app.chosen.delete(p.id);
    const fi = app.faces.findIndex((f) => f.person_id === p.id);
    if (fi >= 0) await unassignFace(fi);
  }
  pushTags(); renderPeople();
});
function faceLabelOf(f) { return f.person ?? t("tr.unassigned"); }
function renderFaceInfo() {
  const n = app.faces.length, named = app.faces.filter((f) => f.person).length;
  $("faceInfo").textContent = n ? t("tr.faceCount", { n, named }) + (app.faceSel >= 0 ? " — " + t("tr.faceSel", { i: app.faceSel + 1, who: faceLabelOf(app.faces[app.faceSel]) }) : "") : t("tr.noFaces");
  $("btnFaceClear").disabled = app.faceSel < 0 || !app.faces[app.faceSel]?.person;
  before.draw(); after.draw();
}
$("btnDetect").onclick = async () => {
  if (!app.cur) { toast(t("save.noFile"), true); return; }
  setBusy(true); $("faceInfo").textContent = t("tr.detecting");
  try { app.faces = await invoke("faces_detect"); app.faceSel = -1; app.sug = null; $("faceSug").innerHTML = ""; if (!app.prefs.treeYearAuto) await guessYear(); } catch (e) { toast(String(e), true); } finally { setBusy(false); }
  renderFaceInfo();
};
async function guessYear() {
  if ($("photoYear").value) return;
  const m = await invoke("get_photo_meta").catch(() => null); if (!m) return;
  const y = await invoke("year_of_text", { text: `${m.date_text} ${m.title} ${m.description}` }).catch(() => null);
  if (y) $("photoYear").value = y;
}
async function selectFace(i) {
  app.faceSel = i; renderFaceInfo(); $("faceSug").innerHTML = "";
  if (app.faces[i].person_id || !app.link?.models) return;
  try {
    const year = +$("photoYear").value || null;
    const s = await invoke("faces_suggest", { index: i, photoYear: year });
    if (app.faceSel !== i) return;
    app.sug = s;
    $("faceSug").innerHTML = (s.list.length ? s.list.map((x, k) => `<div class="sug"><button data-k="${k}" class="primary">${esc(x.label)}</button> <span class="hint">${Math.round(x.similarity * 100)}% — ${esc(x.verdict)}${x.age != null ? ", " + esc(t("tr.age", { n: x.age })) : ""}</span> <button data-rej="${k}" title="${esc(t("tr.notThis"))}">✗</button></div>`).join("") : `<div class="hint">${esc(t("tr.noSuggest"))}</div>`)
      + (s.skipped ? `<div class="hint">${esc(t("tr.skipped", { n: s.skipped }))}</div>` : "");
  } catch (e) { $("faceSug").innerHTML = `<div class="hint">${esc(String(e))}</div>`; }
}
$("faceSug").addEventListener("click", async (e) => {
  const k = e.target.dataset.k ?? e.target.dataset.rej; if (k === undefined || !app.sug) return;
  const s = app.sug.list[+k];
  if (e.target.dataset.rej !== undefined) { await invoke("faces_reject", { index: app.faceSel, personId: s.person_id }); toast(t("tr.rejected")); selectFace(app.faceSel); return; }
  const p = app.people.find((x) => x.id === s.person_id) ?? { id: s.person_id, tag: s.label, label: s.label };
  app.chosen.set(p.id, p); await assignFace(app.faceSel, p); pushTags(); renderPeople();
});
async function assignFace(i, p) {
  try { app.faces[i] = await invoke("faces_assign", { index: i, personId: p.id }); $("faceSug").innerHTML = ""; renderFaceInfo(); }
  catch (e) { toast(String(e), true); }
}
async function unassignFace(i) { app.faces[i] = await invoke("faces_unassign", { index: i }); renderFaceInfo(); }
$("btnFaceClear").onclick = async () => {
  const f = app.faces[app.faceSel]; if (!f?.person_id) return;
  const pid = f.person_id; await unassignFace(app.faceSel);
  if (!app.faces.some((x) => x.person_id === pid)) { app.chosen.delete(pid); pushTags(); renderPeople(); }
};
$("btnNewPerson").onclick = async () => {
  const body = `<div class="grid"><div><label>${esc(t("np.first"))}</label><input data-k="first_name"></div><div><label>${esc(t("np.last"))}</label><input data-k="last_name"></div>
    <div><label>${esc(t("np.maiden"))}</label><input data-k="maiden_name"></div><div><label>${esc(t("np.gender"))}</label><select data-k="gender"><option value="Unknown">—</option><option value="Male">${esc(t("np.male"))}</option><option value="Female">${esc(t("np.female"))}</option></select></div>
    <div><label>${esc(t("np.year"))}</label><input data-k="birth_year" type="number" min="1000" max="2100"></div><div><label>${esc(t("np.where"))}</label><select data-k="outside"><option value="0">${esc(t("np.family"))}</option><option value="1">${esc(t("np.outside"))}</option></select></div>
    <div class="full"><label>${esc(t("np.notes"))}</label><input data-k="notes"></div></div><p class="hint">${esc(t("np.hint"))}</p>`;
  const r = await openDialog({ title: t("tr.newPerson"), wide: true, bodyHtml: body,
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("np.add"), cls: "primary", collect: (ov) => {
      const v = {}; ov.querySelectorAll("[data-k]").forEach((el) => (v[el.dataset.k] = el.value.trim()));
      if (!v.first_name && !v.last_name) { toast(t("np.need"), true); return undefined; } return v; } }] });
  if (!r || r === "no") return;
  try {
    const [p, tid] = await invoke("link_create_person", { person: { first_name: r.first_name, last_name: r.last_name, maiden_name: r.maiden_name, gender: r.gender, birth_year: r.birth_year ? +r.birth_year : null, notes: r.notes }, treeId: app.treeId, outside: r.outside === "1" });
    if (tid !== app.treeId && r.outside === "1") { app.trees = (await invoke("link_open")).trees; }
    app.people.push(p); app.people.sort((a, b) => a.label.localeCompare(b.label, "pl")); // osoba spoza rodziny też trafia na listę — inaczej nie dałoby się jej zaznaczyć na zdjęciu
    app.chosen.set(p.id, p);
    if (app.faceSel >= 0 && !app.faces[app.faceSel].person_id) await assignFace(app.faceSel, p);
    pushTags(); renderPeople(); toast(t("np.added", { name: p.tag }));
  } catch (e) { toast(String(e), true); }
};

// ---------- „Pamięć twarzy”: co zapamiętano (przypisanie twarzy to jedno kliknięcie, więc pomyłkę trzeba umieć cofnąć) ----------
async function memoryDialog() {
  if (!(await ensureLink(false))) { toast(app.link?.message || t("tr.noLink"), true); return; }
  let rows = await invoke("faces_memory_list");
  const body = `<div class="pathrow" style="margin-bottom:6px"><input id="memFilter" placeholder="${esc(t("mem.filter"))}"><span class="hint" id="memCount" style="align-self:center"></span></div>
    <div class="minitable fixedrows" style="max-height:52vh"><table><colgroup><col style="width:28px"><col style="width:34%"><col style="width:12%"><col><col style="width:130px"></colgroup>
    <thead><tr><th></th><th>${esc(t("mem.person"))}</th><th>${esc(t("mem.kind"))}</th><th>${esc(t("mem.source"))}</th><th>${esc(t("mem.date"))}</th></tr></thead><tbody id="memBody"></tbody></table></div><p class="hint">${esc(t("mem.hint"))}</p>`;
  await openDialog({
    title: t("mem.title"), wide: true, bodyHtml: body,
    onOpen: (ov) => {
      const draw = () => {
        const q = ov.querySelector("#memFilter").value.trim().toLowerCase();
        const shown = rows.filter((r) => !q || (r.person ?? "").toLowerCase().includes(q) || r.source_file.toLowerCase().includes(q));
        ov.querySelector("#memBody").innerHTML = shown.map((r) => `<tr data-id="${r.id}" style="${r.person ? "" : "color:var(--danger)"}"><td><input type="checkbox"></td><td title="${esc(r.person ?? t("mem.gone"))}">${esc(r.person ?? t("mem.gone"))}</td><td>${esc(t(r.negative ? "mem.negative" : "mem.positive"))}</td><td title="${esc(r.source_file)}">${esc(r.source_file.split(/[\\/]/).pop())} <span class="hint">${esc(r.created_by)}</span></td><td>${esc((r.created_at || "").slice(0, 10))}</td></tr>`).join("");
        ov.querySelector("#memCount").textContent = t("mem.count", { n: shown.length, all: rows.length });
      };
      ov.querySelector("#memFilter").oninput = draw; draw();
    },
    buttons: [{ id: "close", label: t("close") },
      { id: "del", label: t("mem.delete"), cls: "primary danger", keepOpen: true, collect: (ov) => [...ov.querySelectorAll("#memBody tr")].filter((tr) => tr.querySelector("input").checked).map((tr) => tr.dataset.id),
        action: async (ids, ov) => {
          if (!ids.length) { toast(t("mem.none"), true); throw new Error("brak"); }
          if (!(await askConfirm(t("mem.title"), esc(t("mem.ask", { n: ids.length })), t("mem.delete"), true))) throw new Error("anulowano");
          await invoke("faces_memory_delete", { ids });
          rows = rows.filter((r) => !ids.includes(r.id));
          ov.querySelectorAll("#memBody tr").forEach((tr) => { if (ids.includes(tr.dataset.id)) tr.remove(); });
          toast(t("mem.deleted", { n: ids.length }));
        } }],
  });
}

// ---------- hurtowe rozpoznawanie: pierwsze odciski z folderów osób i nieznane twarze w katalogu ----------
const cropUrls = new Map(); let cropBusy = 0; const cropQueue = [];
function cropImg(ref, size = 64) {
  const img = document.createElement("img"); img.className = "crop"; img.width = size; img.height = size; img.alt = "";
  const key = `${ref.file}|${ref.x},${ref.y},${ref.w},${ref.h}`;
  const go = () => {
    if (cropUrls.has(key)) { img.src = cropUrls.get(key); return; }
    cropQueue.push({ ref, key, img }); pumpCrops();
  };
  go(); return img;
}
function pumpCrops() {
  while (cropBusy < 3 && cropQueue.length) {
    const j = cropQueue.shift(); if (!j.img.isConnected && j.img.dataset.seen) continue;
    cropBusy++;
    invoke("face_crop", { file: j.ref.file, x: j.ref.x, y: j.ref.y, w: j.ref.w, h: j.ref.h }).then((buf) => {
      const u = URL.createObjectURL(new Blob([buf], { type: "image/jpeg" })); cropUrls.set(j.key, u); j.img.src = u;
    }).catch(() => {}).finally(() => { cropBusy--; pumpCrops(); });
  }
}
// Okno postępu skanu (zdarzenia bulk-progress), z przyciskiem Anuluj; zwraca wynik `work()` albo null po błędzie.
async function withBulkProgress(titleKey, work) {
  const ev = window.__TAURI__.event; let un = null, ovRef = null;
  openDialog({ title: t(titleKey), noClose: true, bodyHtml: `<div class="progress"><div id="bBar"></div></div><p id="bText" class="hint">…</p>`,
    buttons: [{ id: "cancel", label: t("cancel"), keepOpen: true, action: () => invoke("batch_cancel") }],
    onOpen: async (ov) => { ovRef = ov; un = await ev.listen("bulk-progress", (e) => { const p = e.payload; ov.querySelector("#bBar").style.width = (100 * p.index / Math.max(1, p.total)) + "%"; ov.querySelector("#bText").textContent = t("batch.progress", { i: p.index, n: p.total, name: p.name }); }); } });
  let res = null;
  try { res = await work(); } catch (e) { toast(String(e), true); }
  un?.(); ovRef?.__close(null);
  return res;
}
async function seedDialog() {
  if (!(await ensureLink(false))) { toast(app.link?.message || t("tr.noLink"), true); return; }
  if (!app.link.models) { toast(t("tr.noModels"), true); return; }
  if (!app.treeId) return;
  const opt = await openDialog({ title: t("seed.title"), bodyHtml: `<p>${esc(t("seed.intro"))}</p><label class="chk"><input type="checkbox" id="seedLoose"> <span>${esc(t("seed.loose"))}</span></label>`,
    buttons: [{ id: "no", label: t("cancel") }, { id: "go", label: t("seed.start"), cls: "primary", collect: (ov) => ({ loose: ov.querySelector("#seedLoose").checked }) }] });
  if (!opt || opt === "no") return;
  const rep = await withBulkProgress("seed.scanning", () => invoke("seed_scan", { treeId: app.treeId, loose: opt.loose }));
  if (!rep) return;
  if (!rep.list.length) { toast(t("seed.none", { c: rep.photos_checked, s: rep.skipped_no_match }), true); return; }
  const body = `<p class="hint">${esc(t("seed.found", { n: rep.list.length, p: rep.persons, c: rep.photos_checked, s: rep.skipped_no_match }))}</p><div class="candgrid" id="seedGrid"></div>`;
  await openDialog({ title: t("seed.title"), wide: true, bodyHtml: body,
    onOpen: (ov) => {
      const g = ov.querySelector("#seedGrid");
      for (const r of rep.list) {
        const d = document.createElement("label"); d.className = "cand"; d.dataset.id = r.face.id;
        d.innerHTML = `<input type="checkbox" checked><span class="who">${esc(r.label)}</span><span class="hint">${esc(r.face.file.split(/[\\/]/).pop())}</span>`;
        d.insertBefore(cropImg(r.face, 72), d.firstChild.nextSibling); g.appendChild(d);
      }
    },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("seed.save"), cls: "primary", keepOpen: true,
      collect: (ov) => [...ov.querySelectorAll(".cand")].filter((c) => c.querySelector("input").checked).map((c) => +c.dataset.id),
      action: async (ids, ov) => {
        if (!ids.length) { toast(t("seed.pick"), true); throw new Error("brak"); }
        const n = await invoke("seed_apply", { ids }); toast(t("seed.saved", { n })); ov.__close(null);
      } }] });
}
async function unknownDialog() {
  if (!(await ensureLink(false))) { toast(app.link?.message || t("tr.noLink"), true); return; }
  if (!app.link.models) { toast(t("tr.noModels"), true); return; }
  if (!app.srcDir) { toast(t("unk.nodir"), true); return; }
  const rep = await withBulkProgress("unk.scanning", () => invoke("unknown_scan", { dir: app.srcDir }));
  if (!rep) return;
  if (!rep.groups.length) { toast(t("unk.none"), true); return; }
  const body = `<p class="hint">${esc(t("unk.found", { f: rep.faces, g: rep.groups.length, p: rep.photos }))}</p><div id="unkList" class="unklist"></div>`;
  await openDialog({ title: t("unk.title"), wide: true, bodyHtml: body,
    onOpen: (ov) => {
      const list = ov.querySelector("#unkList");
      for (const g of rep.groups) {
        const card = document.createElement("div"); card.className = "ugroup";
        const sel = document.createElement("select");
        sel.innerHTML = `<option value="">${esc(t("unk.choose"))}</option>` + app.people.map((p) => `<option value="${p.id}">${esc(p.label)}</option>`).join("");
        if (g.suggestion) { if (![...sel.options].some((o) => o.value === g.suggestion.person_id)) sel.insertAdjacentHTML("beforeend", `<option value="${g.suggestion.person_id}">${esc(g.suggestion.label)}</option>`); sel.value = g.suggestion.person_id; }
        const btn = document.createElement("button"); btn.className = "primary"; btn.textContent = t("unk.assign");
        const head = document.createElement("div"); head.className = "uhead";
        head.innerHTML = `<b>${esc(t("unk.count", { n: g.count }))}</b>` + (g.suggestion ? ` <span class="hint">${esc(t("unk.maybe", { who: g.suggestion.label, p: Math.round(g.suggestion.similarity * 100) }))}</span>` : "");
        const faces = document.createElement("div"); faces.className = "ufaces";
        for (const f of g.faces.slice(0, 12)) faces.appendChild(cropImg(f, 64));
        const row = document.createElement("div"); row.className = "pathrow"; row.append(sel, btn);
        card.append(head, faces, row); list.appendChild(card);
        btn.onclick = async () => {
          if (!sel.value) { toast(t("unk.pick"), true); return; }
          try { const n = await invoke("unknown_apply", { ids: g.faces.map((f) => f.id), personId: sel.value }); toast(t("unk.saved", { n })); card.remove(); }
          catch (e) { toast(String(e), true); }
        };
      }
    },
    buttons: [{ id: "close", label: t("close") }] });
}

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
