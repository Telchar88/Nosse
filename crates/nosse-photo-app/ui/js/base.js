// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse Foto - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Shared: messages and dialogs, application state.

// Nosse Foto — UI. Rust (nosse-photo-core) does the image processing; here: the file list, two previews
// (before/after) with zoom and pan, sliders, the brush, saving and batch processing.

const invoke = async (cmd, args) => {
  try { return await window.__TAURI__.core.invoke(cmd, args); } catch (e) { throw new BackendError(e); }
};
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

// context menu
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
const DEFAULT_S = { name: "Własne", auto_levels: false, white_balance: false, grayscale: false, brightness: 0, contrast: 0, clarity: 0, saturation: 0, denoise: 0, despeckle: 0, crease: 0, sharpen: 0, sharpen_radius: 5 }; // i18n-ignore: the stored default preset name
const app = {
  S: { ...DEFAULT_S },
  brush: { size: 14, softness: 40, strength: 100 },
  brushMode: "Heal",
  tool: "sliders",
  files: [], srcDir: "", destDir: "", cur: null, rotation: 0, saved: new Set(),
  presets: [], builtinNames: [],
  prefs: { alsoJpeg: true, addSuffix: false, tiffLzw: true, jpegQuality: 92, syncViews: true, fullPreview: false, skin: "light", autoStraightenCheck: true, autoStraightenApply: true, metaCarry: false, treeId: null, keepPeople: false, treeCopy: false },
  beforeBmp: null, overlay: document.createElement("canvas"),
  faces: [], faceSel: -1, link: null, trees: [], people: [], chosen: new Map(), treeId: null, personQuery: "", sugs: new Map(), showAll: false, facesDone: false, peopleTouched: false,
};
