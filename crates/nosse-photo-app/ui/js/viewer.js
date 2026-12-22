// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse Foto - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Preview: a canvas with zoom, pan and the brush; recomputing the preview.

// ---------- preview (a canvas with zoom, pan and the brush) ----------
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
  // a view in resolution-independent units (the center as a fraction of the image, zoom relative to the width)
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
      const sc = img.width / app.overlay.width; // the overlay has the preview size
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
      const text = f.person ?? "#" + (i + 1);
      {
        c.font = "600 13px system-ui"; const tw = c.measureText(text).width + 8;
        c.fillStyle = "rgba(0,0,0,.65)"; c.fillRect(x, y - 19, tw, 18);
        c.fillStyle = "#fff"; c.fillText(text, x + 4, y - 5);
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

// ---------- brush: the overlay and saving strokes ----------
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

// ---------- recomputing the preview ----------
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
