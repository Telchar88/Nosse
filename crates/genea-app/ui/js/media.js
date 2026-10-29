// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Genea - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// The migration map and a person's files (photos, documents).

// ---------- mapa migracji ----------
function migrationMap(residences) {
  const pts = residences.filter(hasCoords)
    .map((r, i) => ({ r, i, y: parseInt(yearOf(r.date_from), 10) || Infinity }))
    .sort((a, b) => a.y - b.y || a.i - b.i).map((x) => x.r);
  if (!pts.length) { toast(t("media.mapNone"), true); return; }
  const skipped = residences.length - pts.length;
  openDialog({
    title: t("media.mapTitle"), wide: true,
    bodyHtml: `<div id="map" class="map"></div><div class="hint">${esc(t("media.mapHint"))}${skipped ? ". " + esc(t("media.mapSkipped", { n: skipped })) : ""}</div>`,
    buttons: [{ id: "ok", label: t("common.close"), cls: "primary" }],
    onOpen: (ov) => setTimeout(() => {
      const map = L.map(ov.querySelector("#map"), { worldCopyJump: false, minZoom: 2 });
      const Tiles = L.TileLayer.extend({
        createTile(c, done) {
          const img = document.createElement("img");
          const max = 2 ** c.z;
          if (c.y < 0 || c.y >= max) { done(null, img); return img; }
          invoke("map_tile", { z: c.z, x: ((c.x % max) + max) % max, y: c.y }).then((u) => { img.src = u; done(null, img); }, (e) => done(e, img));
          return img;
        },
      });
      new Tiles("", { maxZoom: 18, attribution: "© OpenStreetMap" }).addTo(map);
      const ll = pts.map((r) => [r.latitude, r.longitude]);
      pts.forEach((r, i) => {
        L.marker(ll[i], { icon: L.divIcon({ className: "", html: `<div class="pin">${i + 1}</div>`, iconSize: [26, 26], iconAnchor: [13, 13] }) })
          .bindPopup(`<b>${esc(r.city || formatAddress(r))}</b><br>${esc([r.date_from, r.date_to].filter(Boolean).join(" – "))}<br>${esc(REASON_KEYS.includes(r.reason) ? reasonLabel(r.reason) : "")}`).addTo(map);
      });
      if (ll.length > 1) L.polyline(ll, { color: "#2f6b45", weight: 3, opacity: 0.8, dashArray: "6 6" }).addTo(map);
      map.fitBounds(L.latLngBounds(ll).pad(0.3), { maxZoom: 12 });
    }, 50),
  });
}

// ---------- a person's files ----------
const CERT_KEYS = ["None", "BirthCertificate", "MarriageCertificate", "DeathCertificate"];
const KIND_KEYS = ["Photo", "Document", "Other"];
const certLabel = (k) => (k && k !== "None" && CERT_KEYS.includes(k) ? t("media.cert." + k) : "");
const kindLabel = (k) => (KIND_KEYS.includes(k) ? t("media.kind." + k) : k);
const fmtSize = (n) => (n >= 1048576 ? (n / 1048576).toFixed(1) + " MB" : Math.max(1, Math.round(n / 1024)) + " KB");

function tagDialog(title, init) {
  return openDialog({
    title, bodyHtml: `<div class="grid">
      <div class="full"><label>${esc(t("media.file"))}</label><div><b>${esc(init.file_name)}</b></div></div>
      <div><label>${esc(t("media.kind"))}</label><select data-k="kind">${KIND_KEYS.map((k) => `<option value="${k}">${esc(kindLabel(k))}</option>`).join("")}</select></div>
      <div><label>${esc(t("media.date"))}</label><input data-k="date" placeholder="${esc(t("media.datePh"))}"></div>
      <div class="full"><label>${esc(t("media.desc"))}</label><input data-k="description" placeholder="${esc(t("media.descPh"))}"></div>
      <div class="full" id="certRow"><label>${esc(t("media.cert"))}</label><select data-k="certificate_type">${CERT_KEYS.map((k) => `<option value="${k}">${esc(certLabel(k) || t("media.certNone"))}</option>`).join("")}</select></div></div>`,
    onOpen: (ov) => {
      for (const el of ov.querySelectorAll("[data-k]")) el.value = init[el.dataset.k] ?? "";
      const sync = () => { ov.querySelector("#certRow").style.display = ov.querySelector("[data-k=kind]").value === "Document" ? "block" : "none"; };
      ov.querySelector("[data-k=kind]").onchange = sync; sync();
    },
    buttons: [{ id: "no", label: t("common.cancel") }, { id: "ok", label: t("common.ok"), cls: "primary",
      collect: (ov) => {
        const r = {};
        for (const el of ov.querySelectorAll("[data-k]")) r[el.dataset.k] = el.value.trim();
        if (r.kind !== "Document") r.certificate_type = "None";
        return r;
      } }],
  });
}

function mediaPane(ov, personId) {
  const pane = ov.querySelector('[data-pane="files"]');
  pane.innerHTML = `<div class="media"><div><div class="minitable fixedrows"><table><colgroup><col style="width:13%"><col style="width:33%"><col style="width:14%"><col style="width:16%"><col style="width:24%"></colgroup><thead><tr><th>${esc(t("media.kind"))}</th><th>${esc(t("media.desc"))}</th><th>${esc(t("media.colDate"))}</th><th>${esc(t("media.colCert"))}</th><th>${esc(t("media.file"))}</th></tr></thead><tbody></tbody></table>
    <div class="empty" style="display:none;padding:18px">${esc(t("media.empty"))}</div></div>
    <div class="btnrow"><button data-a="add" class="primary">${esc(t("media.addBtn"))}</button><button data-a="view">${esc(t("view.button"))}</button><button data-a="edit">${esc(t("media.descBtn"))}</button><button data-a="open">${esc(t("media.openBtn"))}</button><button data-a="del" class="danger">${esc(t("media.delBtn"))}</button></div>
    <div class="hint" style="margin-top:6px">${esc(t("media.hint"))}</div></div>
    <div class="preview" id="prev">${esc(t("media.pick"))}</div></div>`;
  const body = pane.querySelector("tbody"), empty = pane.querySelector(".empty"), prev = pane.querySelector("#prev");
  let list = [], sel = null, prevBlob = null;
  const fileName = (m) => m.file_path.split("/").pop();
  const draw = () => {
    body.innerHTML = list.map((m) => `<tr data-id="${m.id}" class="${m.id === sel ? "sel" : ""}"><td>${esc(kindLabel(m.kind))}</td><td title="${esc(m.description)}">${esc(m.description)}</td><td title="${esc(m.date)}">${esc(m.date)}</td>
      <td>${esc(certLabel(m.certificate_type))}</td><td title="${esc(m.file_path)}">${esc(fileName(m))} <span class="hint">${fmtSize(m.size)}</span></td></tr>`).join("");
    empty.style.display = list.length ? "none" : "block";
    btns();
  };
  const btns = () => { for (const a of ["edit", "open", "del"]) pane.querySelector(`[data-a=${a}]`).disabled = !sel; pane.querySelector("[data-a=view]").disabled = !sel || !previewable(current()); };
  const current = () => list.find((m) => m.id === sel);
  const showPreview = async () => {
    const m = current();
    if (!m) { prev.textContent = t("media.pick"); return; }
    prev.textContent = t("media.loading");
    try {
      const url = await invoke("media_preview", { id: m.id });
      if (current()?.id !== m.id) return;
      if (prevBlob) { URL.revokeObjectURL(prevBlob); prevBlob = null; }
      prev.classList.toggle("clickable", !!url && !url.startsWith("data:application/pdf"));
      if (url && url.startsWith("data:application/pdf")) {
        // A PDF straight in the preview field (the built-in PDF viewer); a blob: address works where data: is sometimes blocked.
        prevBlob = URL.createObjectURL(await (await fetch(url)).blob());
        if (current()?.id !== m.id) { URL.revokeObjectURL(prevBlob); prevBlob = null; return; }
        prev.innerHTML = `<iframe src="${prevBlob}#toolbar=0&navpanes=0"></iframe>`;
      }
      else if (url) { prev.innerHTML = `<img alt="">`; prev.querySelector("img").src = url; }
      else prev.textContent = t("media.noPreview");
    } catch (e) { prev.textContent = String(e); }
  };
  const load = async () => { list = await call("list_media", { personId }); if (!list.some((m) => m.id === sel)) sel = null; draw(); showPreview(); };
  const openSel = async () => { if (sel) await call("open_media", { id: sel }); };
  const viewSel = async () => { const m = current(); if (m) await viewMedia(m.id, fileName(m)); };
  pane.querySelector("[data-a=view]").onclick = viewSel;
  prev.addEventListener("click", () => { if (prev.classList.contains("clickable")) viewSel(); });
  body.addEventListener("click", (e) => { const tr = e.target.closest("tr"); if (tr) { sel = tr.dataset.id; markRow(body, sel); btns(); showPreview(); } });
  body.addEventListener("dblclick", (e) => { if (e.target.closest("tr")) openSel(); });
  // Right click: a quick marking of the record kind (a record certifies a date), removing the marking, opening the file.
  body.addEventListener("contextmenu", (e) => {
    const tr = e.target.closest("tr"); if (!tr) return;
    e.preventDefault();
    sel = tr.dataset.id; markRow(body, sel); btns(); showPreview();
    const items = [["BirthCertificate", "m.certBirth"], ["MarriageCertificate", "m.certMarriage"], ["DeathCertificate", "m.certDeath"], ["None", "m.certClear"], null, ["open", "m.openFile"]];
    const menu = document.createElement("div");
    menu.className = "ctx"; menu.style.display = "block";
    menu.innerHTML = items.map((i) => (i ? `<button data-c="${i[0]}">${esc(t(i[1]))}</button>` : "<hr>")).join("");
    document.body.appendChild(menu);
    menu.style.left = Math.min(e.clientX, window.innerWidth - menu.offsetWidth - 6) + "px";
    menu.style.top = Math.min(e.clientY, window.innerHeight - menu.offsetHeight - 6) + "px";
    const off = () => { menu.remove(); document.removeEventListener("click", off, true); };
    menu.addEventListener("click", async (ev) => {
      const b = ev.target.closest("button"); if (!b) return;
      const m = current(); if (!m) return;
      if (b.dataset.c === "open") { await openSel(); return; }
      await call("update_media", { id: m.id, kind: m.kind, description: m.description, date: m.date, certificateType: b.dataset.c });
      await load(); refreshBadges(ov, personId);
    });
    setTimeout(() => document.addEventListener("click", off, true), 0);
  });
  pane.querySelector("[data-a=open]").onclick = openSel;
  pane.querySelector("[data-a=add]").onclick = async () => {
    const path = await window.__TAURI__.dialog.open({ title: t("media.pickFile"), multiple: false });
    if (!path) return;
    const sug = await call("suggest_file", { path });
    const tag = await tagDialog(t("media.addTitle"), { file_name: sug.file_name, kind: sug.kind, description: "", date: "", certificate_type: "None" });
    if (!tag || tag === "no") return;
    const m = await call("add_media", { treeId: state.treeId, personId, srcPath: path, kind: tag.kind, description: tag.description, date: tag.date, certificateType: tag.certificate_type });
    sel = m.id; toast(t("media.added")); await load();
  };
  pane.querySelector("[data-a=edit]").onclick = async () => {
    const m = current(); if (!m) return;
    const tag = await tagDialog(t("media.descTitle"), { file_name: fileName(m), kind: m.kind, description: m.description, date: m.date, certificate_type: m.certificate_type });
    if (!tag || tag === "no") return;
    await call("update_media", { id: m.id, kind: tag.kind, description: tag.description, date: tag.date, certificateType: tag.certificate_type }); load(); refreshBadges(ov, personId);
  };
  pane.querySelector("[data-a=del]").onclick = async () => {
    const m = current(); if (!m) return;
    if (!(await askConfirm(t("media.delTitle"), t("media.delAsk", { name: esc(fileName(m)) }), t("common.delete"), true))) return;
    await call("delete_media", { id: m.id }); load();
  };
  return load();
}

// A file preview in a large window: a PDF in the window's built-in viewer (WebView2/Edge), an image to scroll.
const previewable = (m) => !!m && /\.(pdf|jpe?g|png|gif|bmp|webp)$/i.test(m.file_path);
async function viewMedia(id, name) {
  const url = await call("media_preview", { id });
  if (!url) { toast(t("view.tooBig"), true); return; }
  let href = null;
  let body;
  if (url.startsWith("data:application/pdf")) {
    href = URL.createObjectURL(await (await fetch(url)).blob()); // blob: works in an iframe where data: is sometimes blocked
    body = `<iframe class="viewer" src="${href}"></iframe>`;
  } else body = `<div class="viewer-img"><img alt="" src="${url}"></div>`;
  await openDialog({ title: name, xl: true, bodyHtml: body, buttons: [{ id: "no", label: t("common.close") }, { id: "open", label: t("view.external"), action: () => call("open_media", { id }) }] });
  if (href) URL.revokeObjectURL(href);
}
