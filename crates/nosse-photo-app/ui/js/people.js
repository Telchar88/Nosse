// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse Foto - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// The "Tree" panel: people, faces, face memory, bulk recognition.

// ---------- the "Tree" panel: people, faces, copying to people's folders ----------
// Soft Polish letters as in Nosse: a base letter matches both base and accented, an accented one only itself.
const baseChar = (c) => c.toLowerCase().replace("ł", "l").normalize("NFD").replace(/[\u0300-\u036f]/g, ""); // i18n-ignore: Polish letter folding
function matchesPrefix(text, prefix) {
  if (!prefix) return true;
  const tt = Array.from(String(text).toLowerCase()), p = Array.from(prefix.toLowerCase());
  return tt.length >= p.length && p.every((pc, i) => (baseChar(pc) === pc ? baseChar(tt[i]) === pc : tt[i] === pc));
}
async function ensureLink(force) {
  if (app.link?.ok && !force) return true;
  const st = await invoke("link_open");
  app.link = st;
  $("linkStatus").innerHTML = st.ok ? (st.models ? "" : esc(t("tr.noModels"))) : `${esc(new BackendError(st.message))} <button id="btnRelink">${esc(t("tr.retry"))}</button>`;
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
async function loadPeople() { app.people = app.treeId ? await invoke("link_persons", { treeId: app.treeId }) : []; renderPeople(); renderFaceInfo(); }
function renderPeople() {
  const q = app.personQuery.trim(), open = !!app.cur;
  $("trSearch").disabled = $("btnNewPerson").disabled = $("btnDetect").disabled = !open;
  $("trAll").hidden = !open || !!q; $("trAll").textContent = t(app.showAll ? "tr.hideAll" : "tr.showAll");
  if (!open) { $("trPeople").innerHTML = `<tr><td class="hint">${esc(t("tr.openFirst"))}</td></tr>`; $("trChosen").textContent = ""; return; }
  // the people in the photo first; the rest of the tree only when asked for, otherwise it looks like a list of suggestions
  const rest = q || app.showAll ? app.people.filter((p) => !app.chosen.has(p.id) && (!q || matchesPrefix(p.last_name, q) || matchesPrefix(p.maiden_name, q))) : [];
  const shown = [...app.chosen.values(), ...rest].slice(0, 400);
  $("trPeople").innerHTML = shown.map((p) => `<tr data-id="${p.id}"><td style="width:26px"><input type="checkbox" ${app.chosen.has(p.id) ? "checked" : ""}></td><td>${esc(p.label)}</td></tr>`).join("") || `<tr><td class="hint">${esc(t(q ? "tr.nobody" : "tr.typeName"))}</td></tr>`;
  $("trChosen").textContent = app.chosen.size ? t("tr.chosen", { list: [...app.chosen.values()].map((p) => p.tag).join("; ") }) : t("tr.chosenNone");
}
function pushTags() { app.peopleTouched = true; invoke("set_people_tags", { names: app.chosen.size ? [...app.chosen.values()].map((p) => p.tag) : null }).catch(() => {}); syncQueueEntry(); }
$("trSel").onchange = async (e) => { app.treeId = e.target.value; app.prefs.treeId = app.treeId; savePrefs(); await loadPeople(); };
$("trAll").onclick = () => { app.showAll = !app.showAll; renderPeople(); };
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
  $("faceInfo").textContent = n ? t("tr.faceCount", { n, named }) + (app.faceSel >= 0 ? " — " + t("tr.faceSel", { i: app.faceSel + 1, who: faceLabelOf(app.faces[app.faceSel]) }) : "") : t(!app.cur ? "tr.openFirst" : app.facesDone ? "tr.noneFound" : "tr.noFaces");
  $("btnFaceClear").disabled = app.faceSel < 0 || !app.faces[app.faceSel]?.person;
  before.draw(); after.draw();
}
// Faces belong to one preview: another photo, rotation, straightening or crop starts over.
let facesSeq = 0;
function resetFaces() { facesSeq++; app.faces = []; app.faceSel = -1; app.sugs.clear(); app.facesDone = false; $("faceSug").innerHTML = ""; }
// Finds the faces, labels those remembered on this photo and shows suggestions for the others. Runs by itself while the "Tree" panel is open.
async function recognizeFaces(byHand) {
  if (!app.cur || (!byHand && (app.tool !== "tree" || !app.link?.ok || !app.link.models))) return;
  resetFaces(); const seq = facesSeq;
  $("faceInfo").textContent = t("tr.detecting");
  try {
    const r = await invoke("faces_detect");
    if (seq !== facesSeq) return;
    if (r) { app.faces = r.faces; await addRemembered(r.others); }
    if (seq !== facesSeq) return;
    app.facesDone = !!r;
    if (!app.prefs.treeYearAuto) await guessYear();
  } catch (e) { if (seq === facesSeq) toast(String(e), true); }
  if (seq !== facesSeq) return;
  renderFaceInfo(); renderPeople();
  await suggestAll(seq);
}
// The people already known to be in the photo: labelled faces, remembered without a face found now, and names from the file's tags
// (only when exactly one person in the tree has that name). They do not count as chosen by hand, so the file's own tags stay.
async function addRemembered(others) {
  if (app.peopleTouched || inQueue(app.cur.path)) return;
  const add = (id, p) => { if (!app.chosen.has(id)) app.chosen.set(id, app.people.find((x) => x.id === id) ?? p); };
  for (const f of app.faces) if (f.person_id) add(f.person_id, { id: f.person_id, tag: f.person, label: f.person });
  for (const p of others) add(p.id, p);
  const path = app.cur.path, m = await invoke("get_photo_meta").catch(() => null);
  if (!m || app.cur.path !== path) return;
  for (const k of m.keywords.split(";").map((x) => x.trim().toLowerCase()).filter(Boolean)) {
    const same = app.people.filter((p) => p.tag.toLowerCase() === k);
    if (same.length === 1) add(same[0].id, same[0]);
  }
}
$("btnDetect").onclick = () => { if (!app.cur) { toast(t("save.noFile"), true); return; } recognizeFaces(true); };
async function guessYear() {
  if ($("photoYear").value) return;
  const m = await invoke("get_photo_meta").catch(() => null); if (!m) return;
  const y = await invoke("year_of_text", { text: `${m.date_text} ${m.title} ${m.description}` }).catch(() => null);
  if (y) $("photoYear").value = y;
}
async function loadSuggestions(i, seq) {
  if (app.faces[i]?.person_id || !app.link?.models) return;
  const s = await invoke("faces_suggest", { index: i, photoYear: +$("photoYear").value || null });
  if (seq === facesSeq) app.sugs.set(i, s);
}
async function suggestAll(seq) {
  if (!app.link?.ok) return;
  try { for (let i = 0; i < app.faces.length && seq === facesSeq; i++) await loadSuggestions(i, seq); } catch (e) { if (seq === facesSeq) toast(String(e), true); }
  if (seq === facesSeq) renderSuggestions();
}
// A clicked face: all its suggestions. No face clicked: the best one for every face without a label.
function renderSuggestions() {
  const one = app.faceSel >= 0, idx = one ? [app.faceSel] : app.faces.map((_, i) => i);
  const row = (i, x, k) => `<div class="sug">${one ? "" : `<span class="hint">#${i + 1}</span> `}<button data-i="${i}" data-k="${k}" class="primary">${esc(x.label)}</button> <span class="hint">${Math.round(x.similarity * 100)}% — ${esc(x.verdict)}${x.age != null ? ", " + esc(t("tr.age", { n: x.age })) : ""}</span> <button data-i="${i}" data-rej="${k}" title="${esc(t("tr.notThis"))}">✗</button></div>`;
  $("faceSug").innerHTML = idx.map((i) => {
    const s = app.sugs.get(i); if (!s || app.faces[i].person_id) return "";
    return s.list.slice(0, one ? 5 : 1).map((x, k) => row(i, x, k)).join("")
      + (one && !s.list.length ? `<div class="hint">${esc(t("tr.noSuggest"))}</div>` : "")
      + (one && s.skipped ? `<div class="hint">${esc(t("tr.skipped", { n: s.skipped }))}</div>` : "");
  }).join("");
}
async function selectFace(i) {
  app.faceSel = i; renderFaceInfo(); $("faceSug").innerHTML = "";
  const seq = facesSeq;
  try { await loadSuggestions(i, seq); } catch (e) { if (seq === facesSeq) toast(String(e), true); return; }
  if (seq === facesSeq && app.faceSel === i) renderSuggestions();
}
$("photoYear").onchange = () => suggestAll(facesSeq);
$("faceSug").addEventListener("click", async (e) => {
  const k = e.target.dataset.k ?? e.target.dataset.rej; if (k === undefined) return;
  const i = +e.target.dataset.i, s = app.sugs.get(i)?.list[+k]; if (!s) return;
  if (e.target.dataset.rej !== undefined) {
    const seq = facesSeq;
    try { await invoke("faces_reject", { index: i, personId: s.person_id }); toast(t("tr.rejected")); await loadSuggestions(i, seq); } catch (x) { toast(String(x), true); }
    if (seq === facesSeq) renderSuggestions();
    return;
  }
  const p = app.people.find((x) => x.id === s.person_id) ?? { id: s.person_id, tag: s.label, label: s.label };
  app.chosen.set(p.id, p); await assignFace(i, p); pushTags(); renderPeople();
});
async function assignFace(i, p) {
  try { app.faces[i] = await invoke("faces_assign", { index: i, personId: p.id }); renderFaceInfo(); renderSuggestions(); }
  catch (e) { toast(String(e), true); }
}
async function unassignFace(i) { app.faces[i] = await invoke("faces_unassign", { index: i }); renderFaceInfo(); await loadSuggestions(i, facesSeq).catch(() => {}); renderSuggestions(); }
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
    app.people.push(p); app.people.sort((a, b) => a.label.localeCompare(b.label, "pl")); // a person from outside the family also goes on the list — otherwise they could not be tagged in a photo
    app.chosen.set(p.id, p);
    if (app.faceSel >= 0 && !app.faces[app.faceSel].person_id) await assignFace(app.faceSel, p);
    pushTags(); renderPeople(); toast(t("np.added", { name: p.tag }));
  } catch (e) { toast(String(e), true); }
};

// ---------- "Face memory": what has been remembered (assigning a face is one click, so a mistake must be reversible) ----------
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

// ---------- bulk recognition: first embeddings from people's folders and unknown faces in a directory ----------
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
// The scan progress window (bulk-progress events), with a Cancel button; returns the result of `work()` or null after an error.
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
