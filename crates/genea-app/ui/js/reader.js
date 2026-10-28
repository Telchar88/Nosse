// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// The record reader: a register scan on a canvas (zoom, pan, selecting a fragment),
// reading through ANY AI chat (a prompt + an image to the clipboard, the answer pasted back), saving an event to people
// with the record as the source and a copy of the scan page. Books (directories) and bookmarks are remembered by the database (scan_books/scan_bookmarks).
// Gestures: the Pan/Select mode (a button), Ctrl = the opposite mode, space = pan, middle/right with movement =
// pan, right without movement = menu, wheel = zoom toward the cursor. The selection is kept in IMAGE coordinates.

const R = (k, v) => t("rd." + k, v);
const CERT_OF = { Baptism: "BirthCertificate", Birth: "BirthCertificate", Marriage: "MarriageCertificate", Death: "DeathCertificate", Burial: "DeathCertificate" };
const MONTH_STEMS = ["styc", "lut", "mar", "kwi", "maj", "czer", "lip", "sier", "wrz", "paźd", "list", "grud"];
const MONTHS_GEN_PL = ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"];
const flat = (s) => String(s ?? "").toLowerCase().normalize("NFD").replace(/[̀-ͯ]/g, "").replace(/ł/g, "l").replace(/[^a-z0-9]/g, "");

function readerPrompt(surnames) {
  const list = surnames.length
    ? `\n\nNAZWISKA W TEJ PARAFII (podpowiedź przy nieczytelnym piśmie; najczęstsze pierwsze): ${surnames.map(([n, c]) => `${n} (${c})`).join(", ")}.\nJeśli nazwisko w akcie wygląda jak jedno z tych — możesz je zaproponować, ale ZAWSZE zapisz to w polu "uwagi" razem z dosłownym odczytem, a pole "oryginal" zostaw tak, jak stoi w akcie. Nazwiska wyraźnie spoza listy zostaw takie, jakie są.`
    : "";
  return `Na załączonym obrazie jest fragment księgi parafialnej (akt chrztu, ślubu lub zgonu). U góry, nad czerwoną linią, widać nagłówek strony (zwykle stoi tam ROK); pod linią — właściwy akt.

Zrób trzy rzeczy: (1) przepisz akt dosłownie, (2) przetłumacz go na polski, (3) wyciągnij daty, osoby i miejsce.

Odpowiedz WYŁĄCZNIE jednym blokiem JSON (bez komentarzy poza nim), z polami — wszystkie opcjonalne:
{
  "rok": 1806, "miesiac": "wrzesień", "dzien": 14,
  "typ": "chrzest | ślub | zgon | pochówek",
  "miejsce": "miejscowość",
  "nr_aktu": "numer aktu, jeśli jest",
  "oryginal": "dosłowny przepis tekstu aktu",
  "tlumaczenie": "tłumaczenie na polski",
  "osoby": ["Imię Nazwisko — rola (np. dziecko, ojciec, matka, panna młoda, świadek)"],
  "uwagi": "niepewności, trudne miejsca, propozycje poprawek"
}

ZASADY: NIE ZGADUJ. Miejsca niepewne oznacz [?] i opisz w "uwagi". Jeśli rok nie jest widoczny w akcie, weź go z nagłówka strony. Brakującą datę zostaw pustą — uzupełni ją człowiek.${list}`;
}

// The chat answer -> fields. Cuts the JSON out of surrounding text and ``` fencing; when it is not JSON — everything goes to the translation.
function parseReaderAnswer(text) {
  const raw = String(text ?? "").trim();
  const a = raw.indexOf("{"), b = raw.lastIndexOf("}");
  let obj = null;
  if (a >= 0 && b > a) { try { obj = JSON.parse(raw.slice(a, b + 1)); } catch { obj = null; } }
  if (!obj || typeof obj !== "object") return { tlumaczenie: raw };
  const out = {};
  for (const [k, v] of Object.entries(obj)) out[flat(k)] = v;
  return out;
}
function monthIndex(v) {
  if (v === undefined || v === null || v === "") return 0;
  const n = parseInt(v, 10);
  if (!isNaN(n) && n >= 1 && n <= 12 && /^\s*\d{1,2}\s*$/.test(String(v))) return n;
  const low = String(v).toLowerCase().trim();
  const i = MONTH_STEMS.findIndex((s) => low.startsWith(s));
  return i >= 0 ? i + 1 : 0;
}
function kindOfText(s) {
  const l = String(s ?? "").toLowerCase();
  if (l.startsWith("chrz")) return "Baptism";
  if (l.startsWith("ślub") || l.startsWith("slub") || l.startsWith("małż") || l.startsWith("malz")) return "Marriage";
  if (l.startsWith("zgon") || l.startsWith("śmier") || l.startsWith("smier")) return "Death";
  if (l.startsWith("pochó") || l.startsWith("pocho")) return "Burial";
  if (l.startsWith("urodz")) return "Birth";
  return "";
}

async function readerDialog() {
  const tree0 = state.treeId;
  const SPOZA = "Osoby spoza rodziny";
  let trees = await call("list_trees");
  let book = null, idx = 0, curPath = "", img = null, resume = null;
  let headerRect = null, sel = null, tool = localStorage.getItem("rd.tool") || "pan";
  const view = { x: 0, y: 0, z: 1 };
  const chosen = new Map(); // id -> { label, treeId }
  let pickTree = tree0 ?? trees[0]?.id, pickPersons = [], pickQuery = "";
  let reqScan = null; // the file and book name at the moment the reading was requested (for the event description)

  const evKinds = ["Baptism", "Birth", "Marriage", "Death", "Burial"];
  const body = `<div class="reader">
    <div class="rd-left">
      <div class="rd-toolbar">
        <button type="button" id="rdOpen">${esc(R("open"))}</button>
        <button type="button" id="rdBooks">${esc(R("books"))} ▾</button>
        <button type="button" id="rdPrev" title="${esc(R("prev"))}">◀</button><span id="rdPos" class="hint rd-pos"></span><button type="button" id="rdNext" title="${esc(R("next"))}">▶</button>
        <button type="button" id="rdZoomOut">−</button><button type="button" id="rdZoomIn">+</button><button type="button" id="rdFit">${esc(R("fit"))}</button><button type="button" id="rd11">1:1</button>
        <button type="button" id="rdToolPan" class="toggle">${esc(R("pan"))}</button><button type="button" id="rdToolSel" class="toggle">${esc(R("select"))}</button>
        <button type="button" id="rdRead" class="primary">${esc(R("read"))}</button>
        <button type="button" id="rdMarks">${esc(R("marks"))} ▾</button>
      </div>
      <div class="rd-canvas" id="rdWrap" tabindex="0"><canvas id="rdCanvas"></canvas><div id="rdEmpty" class="rd-empty">${esc(R("empty"))}</div></div>
      <div class="hint" id="rdStatus">${esc(R("gestures"))}</div>
    </div>
    <div class="rd-right">
      <div class="field"><label>${esc(R("original"))}</label><textarea id="rdOrig" rows="4"></textarea></div>
      <div class="field"><label>${esc(R("translation"))}</label><textarea id="rdTrans" rows="5"></textarea></div>
      <div class="grid">
        <div><label>${esc(R("date"))}</label><input type="hidden" id="rdDate"><div class="dateentry" id="rdDateBox"></div></div>
        <div><label>${esc(R("kind"))}</label><select id="rdKind">${evKinds.map((k) => `<option value="${k}">${esc(eventLabel(k))}</option>`).join("")}</select></div>
        <div><label>${esc(R("actNo"))}</label><input id="rdNo"></div>
        <div><label>${esc(R("place"))}</label><input id="rdPlace"></div>
        <div class="full"><label>${esc(R("remarks"))}</label><textarea id="rdRemarks" rows="2"></textarea></div>
      </div>
      <div class="rd-checks">
        <label class="radios"><input type="checkbox" id="rdSrc" checked> ${esc(R("saveSource"))}</label>
        <label class="radios"><input type="checkbox" id="rdCopy" checked> ${esc(R("copyScan"))}</label>
        <label class="radios"><input type="checkbox" id="rdLog" checked> ${esc(R("writeLog"))}</label>
      </div>
      <div class="section">${esc(R("people"))}</div>
      <div class="rd-pickbar"><select id="rdTree" style="width:auto"></select><input id="rdSearch" placeholder="${esc(R("search"))}" style="flex:1"><button type="button" id="rdAddPerson">${esc(R("addPerson"))} ▾</button></div>
      <div class="minitable rd-people"><table><tbody id="rdPeople"></tbody></table></div>
      <div class="hint" id="rdChosen"></div>
      <div class="btnrow"><button type="button" id="rdClear">${esc(R("clearChosen"))}</button><span class="spacer"></span><button type="button" id="rdSave" class="primary">${esc(R("save"))}</button></div>
    </div>
  </div>`;

  await openDialog({
    title: R("title"), xl: true, cls: "readerdlg", bodyHtml: body,
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
    onOpen: (ov) => {
      const $$ = (id) => ov.querySelector("#" + id);
      const wrap = $$("rdWrap"), cv = $$("rdCanvas"), ctx2 = cv.getContext("2d");
      const status = (msg) => { $$("rdStatus").textContent = msg; };
      DateEntry.attach($$("rdDateBox"), $$("rdDate"));
      const setDate = (v) => { $$("rdDate").value = v; $$("rdDateBox").innerHTML = ""; DateEntry.attach($$("rdDateBox"), $$("rdDate")); };

      // ---------- canvas ----------
      const draw = () => {
        const r = wrap.getBoundingClientRect(), dpr = window.devicePixelRatio || 1;
        if (cv.width !== Math.round(r.width * dpr) || cv.height !== Math.round(r.height * dpr)) { cv.width = Math.round(r.width * dpr); cv.height = Math.round(r.height * dpr); cv.style.width = r.width + "px"; cv.style.height = r.height + "px"; }
        ctx2.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx2.fillStyle = getComputedStyle(wrap).getPropertyValue("--panel") || "#888"; ctx2.fillRect(0, 0, r.width, r.height);
        if (!img) return;
        // only the visible part of the image
        const sx = Math.max(0, -view.x / view.z), sy = Math.max(0, -view.y / view.z);
        const sw = Math.min(img.width, (r.width - view.x) / view.z) - sx;
        const sh = Math.min(img.height, (r.height - view.y) / view.z) - sy;
        if (sw > 0 && sh > 0) {
          ctx2.imageSmoothingQuality = "high";
          ctx2.drawImage(img, sx, sy, sw, sh, view.x + sx * view.z, view.y + sy * view.z, sw * view.z, sh * view.z);
        }
        if (headerRect) {
          const h = toScreen(headerRect);
          ctx2.strokeStyle = "rgba(60,140,255,.9)"; ctx2.setLineDash([6, 4]); ctx2.strokeRect(h.x, h.y, h.w, h.h); ctx2.setLineDash([]);
        }
        if (sel) {
          const s = toScreen(sel);
          ctx2.fillStyle = "rgba(0,0,0,.45)";
          ctx2.fillRect(0, 0, r.width, s.y); ctx2.fillRect(0, s.y + s.h, r.width, r.height - s.y - s.h);
          ctx2.fillRect(0, s.y, s.x, s.h); ctx2.fillRect(s.x + s.w, s.y, r.width - s.x - s.w, s.h);
          ctx2.strokeStyle = "#ffcc33"; ctx2.lineWidth = 2; ctx2.strokeRect(s.x, s.y, s.w, s.h);
          ctx2.fillStyle = "#ffcc33";
          for (const [hx, hy] of handlePoints(s)) ctx2.fillRect(hx - 4, hy - 4, 8, 8);
        }
      };
      const toScreen = (r) => ({ x: view.x + r.x * view.z, y: view.y + r.y * view.z, w: r.w * view.z, h: r.h * view.z });
      const toImg = (px, py) => ({ x: (px - view.x) / view.z, y: (py - view.y) / view.z });
      const handlePoints = (s) => [[s.x, s.y], [s.x + s.w / 2, s.y], [s.x + s.w, s.y], [s.x + s.w, s.y + s.h / 2], [s.x + s.w, s.y + s.h], [s.x + s.w / 2, s.y + s.h], [s.x, s.y + s.h], [s.x, s.y + s.h / 2]];
      const HANDLE_DIR = [[-1, -1], [0, -1], [1, -1], [1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0]];
      const fit = () => {
        if (!img) return;
        const r = wrap.getBoundingClientRect();
        view.z = Math.min(r.width / img.width, r.height / img.height) || 1;
        view.x = (r.width - img.width * view.z) / 2; view.y = (r.height - img.height * view.z) / 2; draw();
      };
      const zoomAt = (px, py, factor) => {
        const before = toImg(px, py);
        view.z = Math.min(8, Math.max(0.02, view.z * factor));
        view.x = px - before.x * view.z; view.y = py - before.y * view.z; draw();
      };
      new ResizeObserver(() => draw()).observe(wrap);

      // ---------- gesty ----------
      let spaceDown = false, drag = null;
      const pos = (e) => { const r = wrap.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
      const effectiveTool = (e) => (spaceDown ? "pan" : e && e.ctrlKey ? (tool === "pan" ? "select" : "pan") : tool);
      const hit = (px, py) => {
        if (!sel) return null;
        const s = toScreen(sel);
        const hp = handlePoints(s).findIndex(([hx, hy]) => Math.abs(px - hx) <= 7 && Math.abs(py - hy) <= 7);
        if (hp >= 0) return { type: "handle", i: hp };
        if (px >= s.x && px <= s.x + s.w && py >= s.y && py <= s.y + s.h) return { type: "move" };
        return null;
      };
      const updateCursor = (e) => {
        let c = "default";
        if (img) {
          const et = effectiveTool(e);
          if (drag && drag.kind === "pan") c = "grabbing";
          else if (et === "pan") c = "grab";
          else {
            const [px, py] = e ? pos(e) : [0, 0];
            const h = e && hit(px, py);
            c = h ? (h.type === "move" ? "move" : ["nwse-resize", "ns-resize", "nesw-resize", "ew-resize", "nwse-resize", "ns-resize", "nesw-resize", "ew-resize"][h.i]) : "crosshair";
          }
        }
        wrap.style.cursor = c;
      };
      wrap.addEventListener("pointerdown", (e) => {
        if (!img) return;
        wrap.focus();
        const [px, py] = pos(e);
        if (e.button === 1 || e.button === 2) { drag = { kind: "pan", sx: px, sy: py, ox: view.x, oy: view.y, moved: false, button: e.button }; wrap.setPointerCapture(e.pointerId); return; }
        if (e.button !== 0) return;
        const et = effectiveTool(e);
        if (et === "pan") { drag = { kind: "pan", sx: px, sy: py, ox: view.x, oy: view.y, moved: true, button: 0 }; }
        else {
          const h = hit(px, py);
          if (h && h.type === "handle") drag = { kind: "resize", i: h.i, orig: { ...sel } };
          else if (h) drag = { kind: "move", sx: px, sy: py, orig: { ...sel } };
          else { const p = toImg(px, py); drag = { kind: "new", a: p, prev: sel ? { ...sel } : null, moved: false }; }
        }
        wrap.setPointerCapture(e.pointerId); updateCursor(e);
      });
      wrap.addEventListener("pointermove", (e) => {
        const [px, py] = pos(e);
        if (!drag) { updateCursor(e); return; }
        if (drag.kind === "pan") {
          if (!drag.moved && Math.hypot(px - drag.sx, py - drag.sy) < 4) return;
          drag.moved = true; view.x = drag.ox + px - drag.sx; view.y = drag.oy + py - drag.sy; draw();
        } else if (drag.kind === "new") {
          const p = toImg(px, py); drag.moved = true;
          const x1 = Math.max(0, Math.min(drag.a.x, p.x)), y1 = Math.max(0, Math.min(drag.a.y, p.y));
          const x2 = Math.min(img.width, Math.max(drag.a.x, p.x)), y2 = Math.min(img.height, Math.max(drag.a.y, p.y));
          sel = { x: x1, y: y1, w: x2 - x1, h: y2 - y1 }; draw();
        } else if (drag.kind === "move") {
          const dx = (px - drag.sx) / view.z, dy = (py - drag.sy) / view.z;
          sel = { ...drag.orig, x: Math.max(0, Math.min(img.width - drag.orig.w, drag.orig.x + dx)), y: Math.max(0, Math.min(img.height - drag.orig.h, drag.orig.y + dy)) }; draw();
        } else if (drag.kind === "resize") {
          const p = toImg(px, py), o = drag.orig, [dx, dy] = HANDLE_DIR[drag.i];
          let l = o.x, r2 = o.x + o.w, tp = o.y, bt = o.y + o.h;
          if (dx < 0) l = p.x; if (dx > 0) r2 = p.x; if (dy < 0) tp = p.y; if (dy > 0) bt = p.y;
          const x1 = Math.max(0, Math.min(l, r2)), x2 = Math.min(img.width, Math.max(l, r2)), y1 = Math.max(0, Math.min(tp, bt)), y2 = Math.min(img.height, Math.max(tp, bt));
          sel = { x: x1, y: y1, w: x2 - x1, h: y2 - y1 }; draw();
        }
      });
      wrap.addEventListener("pointerup", (e) => {
        if (!drag) return;
        const d = drag; drag = null;
        if (d.kind === "new" && (!d.moved || !sel || sel.w * view.z < 8 || sel.h * view.z < 8)) sel = d.prev; // too small a rectangle = the state from before the drag
        if (d.kind === "pan" && d.button === 2 && !d.moved) { const [px, py] = pos(e); showMenu(e.clientX, e.clientY, px, py); }
        draw(); updateCursor(e);
      });
      wrap.addEventListener("contextmenu", (e) => e.preventDefault());
      wrap.addEventListener("wheel", (e) => { if (!img) return; e.preventDefault(); const [px, py] = pos(e); zoomAt(px, py, e.deltaY < 0 ? 1.15 : 1 / 1.15); }, { passive: false });
      // Esc with a selection clears the selection (instead of closing the window): a listener on window in the capture phase
      const escGuard = (e) => {
        if (!ov.isConnected) { window.removeEventListener("keydown", escGuard, true); return; }
        if (e.key === "Escape" && sel && document.activeElement === wrap) { sel = null; draw(); e.stopPropagation(); }
      };
      window.addEventListener("keydown", escGuard, true);
      wrap.addEventListener("keydown", (e) => {
        if (e.key === " ") { spaceDown = true; e.preventDefault(); updateCursor(e); }
        else if (e.key === "ArrowRight" || e.key === "PageDown") { e.preventDefault(); go(1); }
        else if (e.key === "ArrowLeft" || e.key === "PageUp") { e.preventDefault(); go(-1); }
        else if (e.key === "Control") updateCursor(e);
      });
      wrap.addEventListener("keyup", (e) => { if (e.key === " ") spaceDown = false; updateCursor(e); });
      wrap.addEventListener("blur", () => { spaceDown = false; });

      // context menu
      let menuEl = null;
      const closeMenu = () => { menuEl?.remove(); menuEl = null; };
      const popup = (x, y, items) => {
        closeMenu();
        menuEl = document.createElement("div"); menuEl.className = "rd-menu";
        menuEl.innerHTML = items.map((it, i) => it === null ? "<hr>" : `<div class="rd-mi ${it.disabled ? "off" : ""}" data-i="${i}">${esc(it.label)}</div>`).join("");
        menuEl.style.left = Math.min(x, window.innerWidth - 260) + "px"; menuEl.style.top = Math.min(y, window.innerHeight - 30 * items.length - 20) + "px";
        menuEl.addEventListener("click", (e) => { const el = e.target.closest(".rd-mi"); if (!el || el.classList.contains("off")) return; const it = items[+el.dataset.i]; closeMenu(); it.run(); });
        document.body.appendChild(menuEl);
        setTimeout(() => document.addEventListener("pointerdown", function once(ev) { if (!menuEl?.contains(ev.target)) closeMenu(); document.removeEventListener("pointerdown", once, true); }, true), 0);
      };
      const showMenu = (cx, cy) => popup(cx, cy, [
        { label: R("mRead"), disabled: !sel, run: () => readSelection() },
        { label: R("mHeader"), disabled: !sel, run: () => { headerRect = { ...sel }; draw(); status(R("headerSet")); } },
        { label: R("mHeaderReset"), disabled: !headerRect, run: () => { headerRect = defaultHeader(); draw(); } },
        { label: R("mClear"), disabled: !sel, run: () => { sel = null; draw(); } },
      ]);
      const defaultHeader = () => (img ? { x: 0, y: 0, w: img.width, h: Math.round(img.height * 0.16) } : null);

      // ---------- tools ----------
      const syncTools = () => { $$("rdToolPan").classList.toggle("on", tool === "pan"); $$("rdToolSel").classList.toggle("on", tool === "select"); updateCursor(null); };
      const setTool = (v) => { tool = v; try { localStorage.setItem("rd.tool", v); } catch {} syncTools(); };
      $$("rdToolPan").onclick = () => setTool("pan"); $$("rdToolSel").onclick = () => setTool("select");
      syncTools();
      $$("rdZoomIn").onclick = () => { const r = wrap.getBoundingClientRect(); zoomAt(r.width / 2, r.height / 2, 1.25); };
      $$("rdZoomOut").onclick = () => { const r = wrap.getBoundingClientRect(); zoomAt(r.width / 2, r.height / 2, 0.8); };
      $$("rdFit").onclick = fit;
      $$("rd11").onclick = () => { const r = wrap.getBoundingClientRect(); zoomAt(r.width / 2, r.height / 2, 1 / view.z); };

      // ---------- book and navigation ----------
      const join = (folder, name) => folder + (folder.includes("\\") ? "\\" : "/") + name;
      const label = () => {
        if (!book) { $$("rdPos").textContent = ""; return; }
        $$("rdPos").textContent = R("pos", { i: idx + 1, n: book.files.length, name: book.files[idx] });
        $$("rdPos").title = book.name;
      };
      const loadImage = async (path) => {
        status(R("loading"));
        try {
          const url = await invoke("scan_image", { path });
          const im = new Image();
          await new Promise((res, rej) => { im.onload = res; im.onerror = () => rej(new Error(R("badImage"))); im.src = url; });
          img = im; curPath = path; $$("rdEmpty").style.display = "none";
          sel = null; headerRect = defaultHeader(); fit(); status(R("gestures"));
        } catch (e) { toast(String(e.message ?? e), true); status(String(e.message ?? e)); }
      };
      const show = async (i) => {
        if (!book || i < 0 || i >= book.files.length) return;
        idx = i; label();
        await loadImage(join(book.folder_path, book.files[i]));
        invoke("scan_remember", { bookId: book.id, file: book.files[i], page: 1 }).catch(() => {});
      };
      const go = (d) => show(idx + d);
      $$("rdPrev").onclick = () => go(-1); $$("rdNext").onclick = () => go(1);
      const openPath = async (path) => {
        try {
          const o = await invoke("scan_open_book", { path });
          book = o.book; resume = book.resume_file ? { file: book.resume_file } : null;
          const i = book.files.indexOf(o.current);
          await show(i >= 0 ? i : 0);
          if (book.is_new) toast(R("bookNew", { name: book.name, n: book.files.length }));
          else if (book.added || book.missing) toast(R("bookChanged", { name: book.name, n: book.files.length, a: book.added, m: book.missing }));
        } catch (e) { toast(String(e), true); }
      };
      $$("rdOpen").onclick = async () => {
        let last = ""; try { last = localStorage.getItem("rd.dir") || ""; } catch {}
        const path = await window.__TAURI__.dialog.open({ title: R("openTitle"), multiple: false, defaultPath: last || undefined, filters: [{ name: R("scans"), extensions: ["jpg", "jpeg", "png", "tif", "tiff", "bmp", "gif", "webp"] }] });
        if (!path) return;
        try { localStorage.setItem("rd.dir", path.replace(/[\\/][^\\/]*$/, "")); } catch {}
        openPath(path);
      };
      $$("rdBooks").onclick = async (e) => {
        const r = e.currentTarget.getBoundingClientRect();
        const list = await call("scan_books");
        popup(r.left, r.bottom, list.length
          ? list.map((b) => ({ label: `${b.name} — ${b.last_file_name || "—"} (${b.file_count})`, run: () => openPath(join(b.folder_path, b.last_file_name || "")).catch?.(() => {}) }))
          : [{ label: R("noBooks"), disabled: true, run: () => {} }]);
      };
      $$("rdMarks").onclick = (e) => {
        const r = e.currentTarget.getBoundingClientRect();
        popup(r.left, r.bottom, [
          { label: R("markStop"), disabled: !book, run: () => addMark("Stop") },
          { label: R("markCheck"), disabled: !book, run: () => addMark("ToCheck") },
          { label: R("markShow"), disabled: !book, run: () => marksDialog() },
          { label: R("markResume"), disabled: !resume, run: () => { const i = book.files.indexOf(resume.file); if (i >= 0) show(i); } },
          null,
          { label: R("bookRename"), disabled: !book, run: async () => { const n = await askText(R("bookRename"), R("bookName")); if (n && n !== "no") { await call("scan_book_rename", { bookId: book.id, name: n }); book.name = n; toast(R("renamed")); } } },
          { label: R("bookRefresh"), disabled: !book, run: () => openPath(curPath) },
        ]);
      };
      const addMark = async (kind) => {
        let note = "";
        if (kind === "ToCheck") { const n = await askText(R("markCheck"), R("markNote")); if (n === null || n === "no") return; note = n; }
        await call("save_bookmark", { bookmark: { id: crypto.randomUUID(), book_id: book.id, file_name: book.files[idx], page: 1, kind, note } });
        toast(R(kind === "Stop" ? "markedStop" : "markedCheck"));
      };
      const marksDialog = async () => {
        const marks = await call("list_bookmarks", { bookId: book.id });
        const res = await openDialog({
          title: R("markShow"), wide: true,
          bodyHtml: `<div class="minitable" style="max-height:340px"><table><thead><tr><th>${esc(R("markKind"))}</th><th>${esc(R("markFile"))}</th><th>${esc(R("markNote"))}</th><th></th></tr></thead><tbody>${marks.map((m, i) => `<tr data-i="${i}"><td>${esc(R(m.kind === "Stop" ? "kindStop" : "kindCheck"))}</td><td>${esc(m.file_name)}</td><td>${esc(m.note)}</td><td><button type="button" data-del="${i}">×</button></td></tr>`).join("") || `<tr><td colspan="4" class="hint">${esc(R("noMarks"))}</td></tr>`}</tbody></table></div><div class="hint">${esc(R("markHint"))}</div>`,
          buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
          onOpen: (o2) => {
            o2.addEventListener("click", async (e) => { const d = e.target.closest("[data-del]"); if (d) { await call("delete_bookmark", { id: marks[+d.dataset.del].id }); d.closest("tr").remove(); } });
            o2.addEventListener("dblclick", (e) => { const tr = e.target.closest("tr[data-i]"); if (!tr || e.target.closest("button")) return; const i = book.files.indexOf(marks[+tr.dataset.i].file_name); if (i >= 0) { o2.querySelector(".x").click(); show(i); } });
          },
        });
        return res;
      };

      // ---------- reading through AI ----------
      const cropCanvas = () => {
        const c = document.createElement("canvas");
        const hr = headerRect;
        const w = Math.max(Math.round(sel.w), hr ? Math.round(hr.w) : 0), gap = hr ? 8 : 0;
        c.width = w; c.height = Math.round(sel.h) + (hr ? Math.round(hr.h) + gap : 0);
        const g = c.getContext("2d"); g.fillStyle = "#fff"; g.fillRect(0, 0, c.width, c.height);
        let y = 0;
        if (hr) { g.drawImage(img, hr.x, hr.y, hr.w, hr.h, 0, 0, hr.w, hr.h); y = Math.round(hr.h); g.fillStyle = "#e11"; g.fillRect(0, y + 2, c.width, 4); y += gap; }
        g.drawImage(img, sel.x, sel.y, sel.w, sel.h, 0, y, sel.w, sel.h);
        return c;
      };
      async function readSelection() {
        if (!img || !sel) { toast(R("needSel"), true); return; }
        reqScan = { path: curPath, file: book ? book.files[idx] : curPath.split(/[\\/]/).pop(), book: book?.name ?? "" };
        const canvas = cropCanvas();
        const blob = await new Promise((res) => canvas.toBlob(res, "image/png"));
        const previewUrl = URL.createObjectURL(blob);
        const surnames = await call("known_surnames");
        let withNames = true; try { withNames = localStorage.getItem("rd.names") !== "0"; } catch {}
        const textFor = () => readerPrompt(withNames ? surnames : []);
        navigator.clipboard.writeText(textFor()).catch(() => {});
        await openDialog({
          title: R("aiTitle"), wide: true,
          bodyHtml: `<div class="rd-step"><b>1.</b> ${esc(R("aiStep1"))} <button type="button" id="aiCopyPrompt">${esc(R("aiCopyPrompt"))}</button>
              <label class="radios"><input type="checkbox" id="aiNames" ${withNames ? "checked" : ""}> ${esc(R("aiNames"))}</label></div>
            <div class="rd-step"><b>2.</b> ${esc(R("aiStep2"))} <button type="button" id="aiCopyImage">${esc(R("aiCopyImage"))}</button></div>
            <div class="rd-preview"><img src="${previewUrl}" alt=""></div>
            <div class="rd-step"><b>3.</b> ${esc(R("aiStep3"))} <button type="button" id="aiPaste">${esc(R("aiPaste"))}</button> <button type="button" id="aiLoad">${esc(R("aiLoad"))}</button></div>
            <textarea id="aiAnswer" rows="6" placeholder="${esc(R("aiPlaceholder"))}" style="width:100%"></textarea>`,
          buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
          onOpen: (o2) => {
            const q = (id) => o2.querySelector("#" + id);
            q("aiNames").onchange = () => { withNames = q("aiNames").checked; try { localStorage.setItem("rd.names", withNames ? "1" : "0"); } catch {} };
            q("aiCopyPrompt").onclick = async () => { try { await navigator.clipboard.writeText(textFor()); toast(R("copied")); } catch { toast(R("copyFail"), true); } };
            q("aiCopyImage").onclick = async () => { try { await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]); toast(R("copiedImage")); } catch { toast(R("copyImageFail"), true); } };
            const apply = (text) => { applyAnswer(text); o2.querySelector(".x").click(); };
            q("aiPaste").onclick = async () => { try { apply(await navigator.clipboard.readText()); } catch { toast(R("pasteFail"), true); } };
            q("aiLoad").onclick = () => { const v = q("aiAnswer").value.trim(); if (v) apply(v); };
          },
        });
        URL.revokeObjectURL(previewUrl);
      }
      $$("rdRead").onclick = readSelection;
      const applyAnswer = (text) => {
        const a = parseReaderAnswer(text);
        if (a.oryginal) $$("rdOrig").value = String(a.oryginal);
        if (a.tlumaczenie) $$("rdTrans").value = String(a.tlumaczenie);
        const m = monthIndex(a.miesiac), y = parseInt(a.rok, 10), d = parseInt(a.dzien, 10);
        if (y) {
          const gen = tv("date.monthsGen") || MONTHS_GEN_PL;
          setDate([d && m ? d : "", m ? gen[m - 1] : "", y].filter((x) => x !== "").join(" "));
        }
        const k = kindOfText(a.typ); if (k) $$("rdKind").value = k;
        if (a.miejsce) $$("rdPlace").value = String(a.miejsce);
        const no = a.nraktu ?? a.numeraktu; if (no !== undefined && no !== "") $$("rdNo").value = String(no);
        const rem = [];
        if (Array.isArray(a.osoby) && a.osoby.length) rem.push(R("peopleInAct") + ": " + a.osoby.map((x) => (typeof x === "string" ? x : JSON.stringify(x))).join("; "));
        if (a.uwagi) rem.push(String(a.uwagi));
        if (rem.length) $$("rdRemarks").value = rem.join("\n");
        toast(R("answerLoaded"));
      };

      // ---------- people ----------
      const treeSel = $$("rdTree");
      const drawTrees = () => { treeSel.innerHTML = trees.map((tr) => `<option value="${tr.id}" ${tr.id === pickTree ? "selected" : ""}>${esc(tr.name)}</option>`).join(""); };
      const personLabel = (p) => `${p.last_name} ${p.first_name}`.trim() + (p.maiden_name ? ` (z d. ${p.maiden_name})` : "") + (p.birth_year ? `, ${p.birth_year}` : "");
      const drawPeople = () => {
        const q = pickQuery.trim();
        const list = pickPersons.filter((p) => !q || matchesPrefix(p.last_name || "", q) || matchesPrefix(p.maiden_name || "", q)).slice(0, 300);
        $$("rdPeople").innerHTML = list.map((p) => `<tr data-id="${p.id}"><td style="width:28px"><input type="checkbox" ${chosen.has(p.id) ? "checked" : ""}></td><td>${esc(personLabel(p))}</td></tr>`).join("") || `<tr><td class="hint">${esc(R("nobody"))}</td></tr>`;
        $$("rdChosen").textContent = chosen.size ? R("chosen", { list: [...chosen.values()].map((c) => c.label).join("; ") }) : R("chosenNone");
      };
      const loadPickList = async () => { pickPersons = pickTree ? await call("list_persons", { treeId: pickTree }) : []; drawPeople(); };
      treeSel.onchange = () => { pickTree = treeSel.value; loadPickList(); };
      $$("rdSearch").oninput = (e) => { pickQuery = e.target.value; drawPeople(); };
      $$("rdPeople").addEventListener("click", (e) => {
        const tr = e.target.closest("tr[data-id]"); if (!tr) return;
        const cb = tr.querySelector("input"); if (e.target !== cb) cb.checked = !cb.checked;
        const p = pickPersons.find((x) => x.id === tr.dataset.id);
        if (cb.checked) chosen.set(p.id, { label: personLabel(p), treeId: pickTree }); else chosen.delete(p.id);
        $$("rdChosen").textContent = chosen.size ? R("chosen", { list: [...chosen.values()].map((c) => c.label).join("; ") }) : R("chosenNone");
      });
      $$("rdClear").onclick = () => { chosen.clear(); drawPeople(); };
      const addPersonIn = async (treeId) => {
        const before = new Set((await call("list_persons", { treeId })).map((p) => p.id));
        const saved = state.treeId; state.treeId = treeId;
        try { await personForm(null); } finally { state.treeId = saved; }
        pickTree = treeId; drawTrees(); await loadPickList();
        for (const p of pickPersons) if (!before.has(p.id)) chosen.set(p.id, { label: personLabel(p), treeId });
        drawPeople();
      };
      $$("rdAddPerson").onclick = (e) => {
        const r = e.currentTarget.getBoundingClientRect();
        popup(r.left, r.bottom, [
          { label: R("addFamily"), disabled: !pickTree, run: () => addPersonIn(pickTree) },
          { label: R("addOutside"), run: async () => {
              let tr = trees.find((x) => x.name === SPOZA);
              if (!tr) { tr = await call("create_tree", { name: SPOZA }); trees = await call("list_trees"); }
              await addPersonIn(tr.id);
            } },
        ]);
      };

      // ---------- saving a record ----------
      $$("rdSave").onclick = async () => {
        if (!chosen.size) { toast(R("pickSomeone"), true); return; }
        const kind = $$("rdKind").value, date = $$("rdDate").value.trim(), place = $$("rdPlace").value.trim(), no = $$("rdNo").value.trim();
        const orig = $$("rdOrig").value.trim(), trans = $$("rdTrans").value.trim(), remarks = $$("rdRemarks").value.trim();
        const scan = reqScan ?? { path: curPath, file: book ? book.files[idx] : "", book: book?.name ?? "" };
        if (!scan.path) { toast(R("needScan"), true); return; }
        if (!date && !trans && !orig) { toast(R("needContent"), true); return; }
        const notes = [trans, orig ? `[${R("originalTag")}] ${orig}` : "", no ? `${R("actNo")}: ${no}` : "", remarks ? `${R("remarks")}: ${remarks}` : "", `${R("scanTag")}: ${scan.book ? scan.book + " / " : ""}${scan.file}`].filter(Boolean).join("\n\n");
        const names = [...chosen.values()].map((c) => c.label);
        const ok = await askConfirm(R("saveTitle"), esc(R("saveAsk", { kind: eventLabel(kind), date: date || "—", n: chosen.size })) + "<br><br>" + names.map(esc).join("<br>"), R("saveGo"));
        if (!ok) return;
        try {
          let sourceId = null;
          const first = [...chosen.keys()][0];
          if ($$("rdSrc").checked) {
            sourceId = crypto.randomUUID();
            await call("save_source", { source: { id: sourceId, name: `${scan.book ? scan.book + " — " : ""}${scan.file}`, kind: "Document", file_path: scan.path, url: "", notes: orig, person_id: first, repository: "", reference: no, accessed_at: new Date().toISOString().slice(0, 10) } });
          }
          const stats = { events: 0, copied: 0, marked: 0, exists: 0, logs: 0 };
          for (const [pid, c] of chosen) {
            await call("save_event", { event: { id: crypto.randomUUID(), person_id: pid, kind, date, place, notes, source_id: sourceId }, participants: [] });
            stats.events++;
            if ($$("rdCopy").checked) {
              const r = await call("attach_scan", { treeId: c.treeId, personId: pid, srcPath: scan.path, description: `${eventLabel(kind)}${no ? " " + no : ""}`, date, certificateType: CERT_OF[kind] ?? "None" });
              stats[r === "added" ? "copied" : r === "marked" ? "marked" : "exists"]++;
            }
            if ($$("rdLog").checked) {
              await call("save_log", { entry: { id: crypto.randomUUID(), person_id: pid, question_id: null, searched_on: new Date().toISOString().slice(0, 10), searched_where: `${scan.book ? scan.book + " / " : ""}${scan.file}`, outcome: "Found", notes: `${eventLabel(kind)}${date ? ", " + date : ""}${no ? ", " + R("actNo") + " " + no : ""}`, source_id: sourceId } });
              stats.logs++;
            }
          }
          toast(R("saved", stats));
          await loadPersons();
          await proposalsDialog({ kind, date, place, sourceId, ids: [...chosen.keys()] });
        } catch (e) { toast(String(e), true); }
      };

      drawTrees(); loadPickList();
      // resuming: the last book, if it exists
      call("scan_books").then((l) => { if (l.length && !book) status(R("hintBooks")); }).catch(() => {});
    },
  });
}

// ---------- proposals to complete people's data from a record (was / will be) ----------
// Rules: a row with a DIFFERENT value in the database is orange and NEVER pre-selected; people clearly
// outside the count (a birth year ±1 from the record for a baptism, someone who died in another year for a death) are skipped; only the ONLY
// matching protagonist of the record is pre-selected — with several candidates a human decides. Nothing is saved without clicking "Save selected".
async function proposalsDialog({ kind, date, place, sourceId, ids }) {
  const year = (s) => { const m = /(?<!\d)(1[5-9]\d{2}|20\d{2})(?!\d)/.exec(s || ""); return m ? +m[1] : null; };
  const actYear = year(date);
  const locality = (place || "").split(",")[0].trim();
  const people = [];
  for (const id of ids) { const p = await invoke("get_person", { id }); if (p) people.push(p); }
  const name = (p) => `${p.last_name} ${p.first_name}`.trim();
  const rows = [];
  const add = (p, field, label, was, will, plausible) => {
    if (!will || was === will) return;
    rows.push({ p, field, label, was: was || "", will, differs: !!was && was !== will, plausible });
  };
  if (kind === "Baptism" || kind === "Birth") {
    for (const p of people) {
      const by = p.birth_year ?? year(p.birth_date);
      if (by && actYear && Math.abs(by - actYear) > 1) continue;
      add(p, "birth_date", R("fBirthDate"), p.birth_date, date, !by || !actYear || by === actYear);
      add(p, "birth_place", R("fBirthPlace"), p.birth_place, locality, true);
    }
  } else if (kind === "Death") {
    for (const p of people) {
      const dy = year(p.death_date);
      if (dy && actYear && dy !== actYear) continue;
      add(p, "death_date", R("fDeathDate"), p.death_date, date, true);
      add(p, "death_place", R("fDeathPlace"), p.death_place, locality, true);
    }
  }
  const marriages = [];
  if (kind === "Marriage") {
    const seen = new Set();
    for (const p of people) {
      for (const m of await invoke("get_family", { personId: p.id })) {
        if (m.role !== "spouse" || !ids.includes(m.person.id) || seen.has(m.relationship_id)) continue;
        seen.add(m.relationship_id);
        const label = `${name(p)} + ${name(m.person)}`;
        marriages.push({ id: m.relationship_id, label, was: { date: m.date, place: m.place } });
      }
    }
  }
  const heroes = new Set(rows.map((r) => r.p.id));
  const single = heroes.size === 1;
  const mrows = [];
  for (const m of marriages) {
    if (date && date !== m.was.date) mrows.push({ m, field: "date", label: R("fWedDate"), was: m.was.date || "", will: date, differs: !!m.was.date });
    if (locality && locality !== m.was.place) mrows.push({ m, field: "place", label: R("fWedPlace"), was: m.was.place || "", will: locality, differs: !!m.was.place });
    if (sourceId) mrows.push({ m, field: "source", label: R("fWedSource"), was: "", will: R("fThisSource"), differs: false });
  }
  if (!rows.length && !mrows.length) return;
  const pre = (r) => !r.differs && (r.m ? marriages.length === 1 : single);
  const tr = (r, i, who) => `<tr data-i="${i}" class="${r.differs ? "differs" : ""}"><td><input type="checkbox" ${pre(r) ? "checked" : ""}></td><td>${esc(who)}</td><td>${esc(r.label)}</td><td>${esc(r.was || "—")}</td><td>${esc(r.will)}</td></tr>`;
  const html = `<p class="hint">${esc(R("propHint"))}</p><div class="minitable fixedrows" style="max-height:46vh"><table><colgroup><col style="width:30px"><col style="width:30%"><col style="width:18%"><col style="width:26%"><col></colgroup>
    <thead><tr><th></th><th>${esc(R("propPerson"))}</th><th>${esc(R("propField"))}</th><th>${esc(R("propWas"))}</th><th>${esc(R("propWill"))}</th></tr></thead><tbody>
    ${rows.map((r, i) => tr(r, "p" + i, name(r.p))).join("")}${mrows.map((r, i) => tr(r, "m" + i, r.m.label)).join("")}</tbody></table></div>`;
  const res = await openDialog({
    title: R("propTitle"), wide: true, bodyHtml: html,
    buttons: [{ id: "no", label: R("propSkip") }, { id: "ok", label: R("propSave"), cls: "primary", collect: (ov) => [...ov.querySelectorAll("tbody tr")].filter((x) => x.querySelector("input").checked).map((x) => x.dataset.i) }],
  });
  if (!res || res === "no" || !res.length) return;
  const changes = res.filter((k) => k[0] === "p").map((k) => rows[+k.slice(1)]).map((r) => ({ personId: r.p.id, field: r.field, value: r.will }));
  const byM = {};
  for (const k of res.filter((k) => k[0] === "m")) { const r = mrows[+k.slice(1)]; (byM[r.m.id] ??= { relationshipId: r.m.id, date: null, place: null, sourceId: null }); if (r.field === "source") byM[r.m.id].sourceId = sourceId; else byM[r.m.id][r.field] = r.will; }
  const n = await call("apply_act_changes", { changes, marriages: Object.values(byM) });
  toast(R("propDone", { n }));
  await loadPersons();
}