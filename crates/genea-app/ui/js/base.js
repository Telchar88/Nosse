// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Genea - interfejs. Skrypty ładowane po kolei w jednym zakresie globalnym (patrz index.html); kolejność ma znaczenie.
// Wspólne: pomocniki DOM, komunikaty, okna dialogowe, dopasowanie nazwisk (polskie litery).

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

const state = { trees: [], treeId: null, persons: [], selectedId: null, parents: {}, defaultTreeId: null };

// ---------- komunikaty ----------
let toastTimer;
function toast(msg, isErr) {
  const t = $("toast");
  t.textContent = msg;
  t.className = isErr ? "err" : "";
  t.style.display = "block";
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.style.display = "none"), isErr ? 7000 : 3500);
}
async function call(cmd, args) {
  try { return await invoke(cmd, args); }
  catch (e) { toast(String(e), true); throw e; }
}

// ---------- okna dialogowe ----------
const dialogStack = [];
function openDialog({ title, bodyHtml, wide, fixed, xl, cls, buttons, onOpen }) {
  return new Promise((resolve) => {
    const ov = document.createElement("div");
    ov.className = "overlay";
    ov.innerHTML = `<div class="dialog ${wide ? "wide" : ""} ${fixed ? "fixed" : ""} ${xl ? "xl" : ""} ${cls || ""}" role="dialog" aria-modal="true">
      <h3><span>${esc(title)}</span><button type="button" class="x" aria-label="${esc(typeof t === "function" ? t("close") : "Zamknij")}" title="${esc(typeof t === "function" ? t("close") : "Zamknij")}">×</button></h3><div class="body">${bodyHtml}</div><div class="actions"></div></div>`;
    const actions = ov.querySelector(".actions");
    const close = (v) => { document.removeEventListener("keydown", onKey, true); dialogStack.splice(dialogStack.indexOf(ov), 1); ov.remove(); resolve(v); };
    const onKey = (e) => { if (e.key === "Escape" && dialogStack[dialogStack.length - 1] === ov) { e.stopPropagation(); close(null); } };
    dialogStack.push(ov);
    document.addEventListener("keydown", onKey, true);
    ov.querySelector(".x").onclick = () => close(null);   // krzyżyk = to samo co Esc
    for (const b of buttons) {
      const el = document.createElement("button");
      el.textContent = b.label;
      if (b.cls) el.className = b.cls;
      el.dataset.id = b.id;
      el.onclick = async () => {
        const v = b.collect ? b.collect(ov) : b.id;
        if (v === undefined) return;       // walidacja nie przeszła
        if (b.action) { try { await b.action(v, ov); } catch { return; } }
        close(v);
      };
      actions.appendChild(el);
    }
    document.body.appendChild(ov);
    onOpen && onOpen(ov);
    const first = ov.querySelector("input, select, textarea");
    if (first) first.focus();
  });
}
const askText = (title, label, placeholder = "") => openDialog({
  title, bodyHtml: `<div class="field"><label>${esc(label)}</label><input id="dlgText" placeholder="${esc(placeholder)}"></div>`,
  buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "OK", cls: "primary", collect: (ov) => { const v = ov.querySelector("#dlgText").value.trim(); return v || undefined; } }],
  onOpen: (ov) => ov.querySelector("#dlgText").addEventListener("keydown", (e) => { if (e.key === "Enter") ov.querySelector('[data-id="ok"]').click(); }),
});
const askConfirm = (title, text, okLabel = "Tak", danger = false) => openDialog({
  title, bodyHtml: `<p>${text}</p>`,
  buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: okLabel, cls: danger ? "primary danger" : "primary" }],
}).then((v) => v === "ok");

// Zaznacza wiersz bez przebudowy tabeli (przebudowa między kliknięciami psuje dwuklik).
const markRow = (tbody, id) => tbody.querySelectorAll("tr").forEach((r) => r.classList.toggle("sel", r.dataset.id === id));
const askChoice = (title, text, buttons) => openDialog({ title, bodyHtml: `<p>${text}</p>`, buttons });

// ---------- dopasowanie nazwisk (miękkie polskie litery) ----------
const baseChar = (c) => c.toLowerCase().replace("ł", "l").normalize("NFD").replace(/[̀-ͯ]/g, "");
function matchesPrefix(text, prefix) {
  if (!prefix) return true;
  const t = Array.from(text.toLowerCase()), p = Array.from(prefix.toLowerCase());
  if (t.length < p.length) return false;
  return p.every((pc, i) => (baseChar(pc) === pc ? baseChar(t[i]) === pc : t[i] === pc));
}
const yearOf = (s) => { const m = /(?<!\d)(1\d{3}|2[01]\d{2})(?!\d)/.exec(s || ""); return m ? m[1] : ""; };
const genderLabel = { get Male() { return t("gender.Male"); }, get Female() { return t("gender.Female"); }, get Unknown() { return ""; } };
