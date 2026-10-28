// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Life facts: the list of a person's events and weddings, the fact window (participants, source), picking and editing sources, markers next to dates.
// Depends on base.js (and the following basic files) (openDialog, askConfirm, call, toast, state, pickPerson, markRow, esc, $), dateentry.js and i18n.js.

const EVENT_KINDS = ["Baptism", "Birth", "Death", "Burial", "Marriage", "School", "Other"];
const SOURCE_KINDS = ["Document", "Website", "OralRelation", "Other"];
const rolesFor = (kind) => (kind === "Baptism" ? ["Godfather", "Godmother", "Other"] : kind === "Marriage" ? ["Witness", "Other"] : null);
const eventLabel = (k) => { const v = tv("ev." + k); return v ?? k; }; // an unknown kind from the data is shown as it is
const roleLabel2 = (r) => tv("role." + r) ?? r;

// ---------- sources ----------
async function sourceDialog(src, personId) {
  const s = src ?? { id: crypto.randomUUID(), name: "", kind: "Document", file_path: "", url: "", notes: "", person_id: personId ?? null, repository: "", reference: "", accessed_at: "" };
  const f = (k, key, extra = "") => `<div ${extra}><label>${esc(t(key))}</label><input data-k="${k}"></div>`;
  const res = await openDialog({
    title: t(src ? "src.edit" : "src.new"),
    bodyHtml: `<div class="grid">
      <div class="full"><label>${esc(t("src.name"))}</label><input data-k="name"></div>
      <div><label>${esc(t("src.kind"))}</label><select data-k="kind">${SOURCE_KINDS.map((k) => `<option value="${k}">${esc(tv("src.kind." + k) ?? k)}</option>`).join("")}</select></div>
      ${f("accessed_at", "src.accessed")}
      ${f("repository", "src.repository")}${f("reference", "src.reference")}
      <div class="full"><label>${esc(t("src.file"))}</label><div class="btnrow"><input data-k="file_path" style="flex:1"><button type="button" id="srcPick">${esc(t("pick"))}</button></div></div>
      <div class="full"><label>${esc(t("src.url"))}</label><input data-k="url"></div>
      <div class="full"><label>${esc(t("src.notes"))}</label><textarea data-k="notes" style="min-height:70px"></textarea></div></div>`,
    onOpen: (ov) => {
      for (const el of ov.querySelectorAll("[data-k]")) el.value = s[el.dataset.k] ?? "";
      ov.querySelector("#srcPick").onclick = async () => { const p = await window.__TAURI__.dialog.open({ title: t("src.file"), multiple: false }); if (p) ov.querySelector('[data-k="file_path"]').value = p; };
    },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("save"), cls: "primary",
      collect: (ov) => {
        const v = { ...s }; for (const el of ov.querySelectorAll("[data-k]")) v[el.dataset.k] = el.value;
        if (!v.name.trim()) { toast(t("src.needName"), true); return undefined; }
        return v;
      },
      action: (v) => call("save_source", { source: v }) }],
  });
  return res && res !== "no" ? res : null;
}

// Picking a source from a list. Returns { id, name } or null. The current person's sources are bold and at the top.
async function sourcePicker(personId) {
  let all = [];
  const load = async () => { all = await call("list_sources"); };
  await load();
  let chosen = null;
  const res = await openDialog({
    title: t("src.pick"), wide: true,
    bodyHtml: `<div class="field"><label>${esc(t("src.search"))}</label><input id="spQ"></div>
      <div class="minitable" style="max-height:320px;margin-top:8px"><table><thead><tr><th>${esc(t("src.name"))}</th><th>${esc(t("src.reference"))}</th><th>${esc(t("src.person"))}</th><th>${esc(t("src.uses"))}</th></tr></thead><tbody id="spBody"></tbody></table></div>
      <div class="btnrow"><button type="button" id="spNew">${esc(t("src.new"))}</button><button type="button" id="spEdit">${esc(t("btn.edit"))}</button><button type="button" id="spDel" class="danger">${esc(t("btn.delTreeShort"))}</button></div>`,
    onOpen: (ov) => {
      const body = ov.querySelector("#spBody"), q = ov.querySelector("#spQ");
      let sel = null;
      const rows = () => {
        const term = q.value.trim().toLowerCase();
        const hit = (x) => !term || [x.name, x.reference, x.repository, x.person_name].some((v) => (v || "").toLowerCase().includes(term));
        const own = (x) => (x.person_id === personId ? 0 : 1);
        return all.filter(hit).sort((a, b) => own(a) - own(b) || a.name.localeCompare(b.name));
      };
      const draw = () => {
        const list = rows();
        body.innerHTML = list.map((x) => `<tr data-id="${x.id}" class="${x.id === sel ? "sel" : ""}" style="${x.person_id === personId ? "font-weight:600" : ""}"><td>${esc(x.name)}</td><td>${esc(x.reference)}</td><td>${esc(x.person_name)}</td><td>${x.uses}</td></tr>`).join("")
          || `<tr><td colspan="4" class="hint">${esc(t("src.none"))}</td></tr>`;
        ov.querySelector("#spEdit").disabled = ov.querySelector("#spDel").disabled = !sel;
      };
      const cur = () => all.find((x) => x.id === sel);
      q.oninput = draw;
      body.addEventListener("click", (e) => { const tr = e.target.closest("tr[data-id]"); if (tr) { sel = tr.dataset.id; markRow(body, sel); ov.querySelector("#spEdit").disabled = ov.querySelector("#spDel").disabled = false; } });
      body.addEventListener("dblclick", (e) => { if (e.target.closest("tr[data-id]")) ov.querySelector('[data-id="ok"]').click(); });
      ov.querySelector("#spNew").onclick = async () => { const r = await sourceDialog(null, personId); if (r) { await load(); sel = r.id; draw(); } };
      ov.querySelector("#spEdit").onclick = async () => { const c = cur(); if (!c) return; const r = await sourceDialog(c, personId); if (r) { await load(); draw(); } };
      ov.querySelector("#spDel").onclick = async () => {
        const c = cur(); if (!c) return;
        if (!(await askConfirm(t("src.delete"), esc(t("src.deleteAsk", { name: c.name, n: c.uses })), t("btn.delTreeShort"), true))) return;
        await call("delete_source", { id: c.id }); sel = null; await load(); draw();
      };
      draw(); q.focus();
      ov.__pickedSource = () => cur();
    },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("src.choose"), cls: "primary",
      collect: (ov) => { const c = ov.__pickedSource(); if (!c) { toast(t("src.selectOne"), true); return undefined; } chosen = { id: c.id, name: c.name }; return "ok"; } }],
  });
  return res === "ok" ? chosen : null;
}

// The "Source: … [Choose…] [Detach]" field. Returns { el, get() }.
function sourceField(initialId, initialName, personId) {
  let id = initialId ?? null, name = initialName ?? "";
  const el = document.createElement("div");
  el.className = "field";
  const draw = () => {
    el.innerHTML = `<label>${esc(t("src.label"))}</label><div class="btnrow"><b class="srcname" style="flex:1">${id ? esc(name) : `<span class="hint">${esc(t("src.noSource"))}</span>`}</b>
      <button type="button" data-a="pick">${esc(t("src.choose2"))}</button><button type="button" data-a="clear" ${id ? "" : "disabled"}>${esc(t("src.detach"))}</button></div>`;
    el.querySelector('[data-a="pick"]').onclick = async () => { const r = await sourcePicker(personId); if (r) { id = r.id; name = r.name; draw(); } };
    el.querySelector('[data-a="clear"]').onclick = () => { id = null; name = ""; draw(); };
  };
  draw();
  return { el, get: () => id };
}

// ---------- participants (godparents, witnesses) ----------
function participantsEditor(initial, person) {
  const el = document.createElement("div");
  let rows = initial.map((p) => ({ role: p.role, person_id: p.person_id ?? null, name: p.name ?? "" }));
  let roles = ["Other"];
  const draw = () => {
    el.innerHTML = `<div class="minitable" style="max-height:none;overflow:visible"><table><tbody>${rows.map((r, i) => `<tr data-i="${i}"><td style="width:180px"><select data-f="role">${roles.concat(roles.includes(r.role) ? [] : [r.role]).map((x) => `<option value="${x}" ${x === r.role ? "selected" : ""}>${esc(roleLabel2(x))}</option>`).join("")}</select></td>
        <td><input data-f="name" value="${esc(r.name)}" ${r.person_id ? "readonly" : ""} placeholder="${esc(t("part.namePh"))}" ${r.person_id ? 'style="font-weight:600"' : ""}></td>
        <td style="white-space:nowrap"><button type="button" data-a="tree">${esc(t("part.fromTree"))}</button> <button type="button" data-a="unlink" ${r.person_id ? "" : "disabled"}>${esc(t("part.unlink"))}</button>
        <button type="button" data-a="rm" class="danger">×</button></td></tr>`).join("")}</tbody></table></div>
      <button type="button" data-a="add" style="margin-top:6px">${esc(t("part.add"))}</button>`;
  };
  el.addEventListener("input", (e) => { const tr = e.target.closest("tr[data-i]"); if (tr && e.target.dataset.f === "name") rows[+tr.dataset.i].name = e.target.value; });
  el.addEventListener("change", (e) => { const tr = e.target.closest("tr[data-i]"); if (tr && e.target.dataset.f === "role") rows[+tr.dataset.i].role = e.target.value; });
  el.addEventListener("click", async (e) => {
    const b = e.target.closest("button"); if (!b) return;
    const tr = b.closest("tr[data-i]"), i = tr ? +tr.dataset.i : -1;
    if (b.dataset.a === "add") { rows.push({ role: roles[0], person_id: null, name: "" }); draw(); }
    else if (b.dataset.a === "rm") { rows.splice(i, 1); draw(); }
    else if (b.dataset.a === "unlink") { rows[i].person_id = null; draw(); }
    else if (b.dataset.a === "tree") {
      const id = await pickPerson(new Set([person.id]));
      if (id) { const p = state.persons.find((x) => x.id === id); rows[i].person_id = id; rows[i].name = p ? `${p.last_name} ${p.first_name}`.trim() : ""; draw(); }
    }
  });
  draw();
  return {
    el,
    // convert=true only after the user changes the fact kind; on opening, the roles from the data stay untouched.
    setRoles(list, convert) { roles = list; if (convert) rows = rows.map((r) => ({ ...r, role: list.includes(r.role) ? r.role : "Other" })); draw(); },
    get: () => rows.filter((r) => r.person_id || r.name.trim()).map((r) => ({ role: r.role, person_id: r.person_id, name: r.person_id ? "" : r.name.trim(), notes: "" })),
  };
}

// ---------- okno faktu ----------
// fact: a row from list_facts or null (a new event). Returns true when saved.
async function factDialog(fact, person) {
  const isMarriage = fact?.owner === "marriage";
  const kindNow = fact?.kind ?? "Baptism";
  const known = EVENT_KINDS.includes(kindNow) ? EVENT_KINDS : [...EVENT_KINDS, kindNow];
  const src = sourceField(fact?.source_id, fact?.source_name, person.id);
  const parts = participantsEditor(fact?.participants ?? [], person);
  const title = isMarriage ? t("fact.marriageWith", { name: fact.other_person?.name ?? "" }) : t(fact ? "fact.edit" : "fact.add");
  const res = await openDialog({
    title, wide: true,
    bodyHtml: `<div class="grid">
      ${isMarriage ? "" : `<div><label>${esc(t("fact.kind"))}</label><select data-k="kind">${known.map((k) => `<option value="${esc(k)}">${esc(eventLabel(k))}</option>`).join("")}</select></div>`}
      <div class="${isMarriage ? "" : ""}"><label>${esc(t("fact.date"))}</label><input type="hidden" data-k="date"><div class="dateentry" data-date="date"></div></div>
      <div class="full"><label>${esc(t("fact.place"))}</label><input data-k="place"></div>
      <div class="full"><label>${esc(t("fact.notes"))}</label><textarea data-k="notes" style="min-height:70px"></textarea></div>
      <div class="full" id="factSrc"></div>
      <div class="full" id="factParts"><div class="section">${esc(t(isMarriage ? "fact.witnesses" : "fact.participants"))}</div></div></div>`,
    onOpen: (ov) => {
      const base = fact ?? { kind: "Baptism", date: "", place: "", notes: "" };
      for (const el of ov.querySelectorAll("[data-k]")) el.value = base[el.dataset.k] ?? "";
      ov.querySelectorAll("[data-date]").forEach((box) => DateEntry.attach(box, ov.querySelector(`[data-k="${box.dataset.date}"]`)));
      ov.querySelector("#factSrc").appendChild(src.el);
      ov.querySelector("#factParts").appendChild(parts.el);
      const holder = ov.querySelector("#factParts");
      const apply = (convert) => {
        const kind = isMarriage ? "Marriage" : ov.querySelector('[data-k="kind"]').value;
        const roles = rolesFor(kind);
        holder.style.display = roles ? "" : "none";
        if (roles) parts.setRoles(roles, convert);
      };
      if (!isMarriage) ov.querySelector('[data-k="kind"]').addEventListener("change", () => apply(true));
      apply(false);
    },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("save"), cls: "primary",
      collect: (ov) => {
        const v = {}; for (const el of ov.querySelectorAll("[data-k]")) v[el.dataset.k] = el.value;
        v.kind = isMarriage ? "Marriage" : v.kind;
        return v;
      },
      action: async (v) => {
        const witnesses = rolesFor(v.kind) ? parts.get() : [];
        if (isMarriage) {
          await call("save_marriage", { relationshipId: fact.id, date: v.date, place: v.place, notes: v.notes, sourceId: src.get(), witnesses });
        } else {
          await call("save_event", { event: { id: fact?.id ?? crypto.randomUUID(), person_id: person.id, kind: v.kind, date: v.date, place: v.place, notes: v.notes, source_id: src.get() }, participants: witnesses });
        }
      } }],
  });
  return !!res && res !== "no";
}

// ---------- the "Life facts" tab ----------
function factsPane(ov, person, afterChange) {
  const pane = ov.querySelector('[data-pane="facts"]');
  pane.innerHTML = `<div class="minitable fixedrows" style="max-height:330px"><table><colgroup><col style="width:24%"><col style="width:15%"><col style="width:22%"><col style="width:24%"><col style="width:15%"></colgroup><thead><tr><th>${esc(t("fact.kind"))}</th><th>${esc(t("fact.date"))}</th><th>${esc(t("fact.place"))}</th><th>${esc(t("fact.participants"))}</th><th>${esc(t("src.label"))}</th></tr></thead><tbody></tbody></table>
      <div class="empty" style="display:none;padding:18px">${esc(t("fact.none"))}</div></div>
    <div class="btnrow"><button data-a="add" class="primary">${esc(t("fact.add"))}</button><button data-a="edit">${esc(t("btn.edit"))}</button><button data-a="del" class="danger">${esc(t("btn.delTreeShort"))}</button></div>
    <div class="hint" style="margin-top:6px">${esc(t("fact.hint"))}</div>`;
  const body = pane.querySelector("tbody"), empty = pane.querySelector(".empty");
  let facts = [], sel = null;
  const key = (f) => f.owner + ":" + f.id;
  const current = () => facts.find((f) => key(f) === sel);
  const partsText = (f) => f.participants.map((p) => `${roleLabel2(p.role)}: ${p.name}`).join("; ");
  const draw = () => {
    body.innerHTML = facts.map((f) => {
      const m = f.owner === "marriage";
      const kind = m ? `${eventLabel("Marriage")} — ${f.other_person?.name ?? ""}${f.certified ? ` <span class="badge">${esc(t("badge.marriageCert"))}</span>` : ""}` : esc(eventLabel(f.kind));
      return `<tr data-id="${key(f)}" class="${key(f) === sel ? "sel" : ""} ${m ? "fact-marriage" : ""}"><td>${kind}</td><td title="${esc(f.date)}">${esc(f.date)}</td><td title="${esc(f.place)}">${esc(f.place)}</td><td title="${esc(partsText(f))}">${esc(partsText(f))}</td><td title="${esc(f.source_name)}">${esc(f.source_name)}</td></tr>`;
    }).join("");
    empty.style.display = facts.length ? "none" : "block";
    btns();
  };
  const btns = () => {
    const c = current();
    pane.querySelector("[data-a=edit]").disabled = !c;
    pane.querySelector("[data-a=del]").disabled = !c || c.owner === "marriage";
  };
  const load = async () => {
    const v = await call("list_facts", { personId: person.id });
    facts = v.facts.sort((a, b) => DateEntry.sortKey(a.date) - DateEntry.sortKey(b.date));
    if (!current()) sel = null;
    draw();
    if (afterChange) afterChange(v);
  };
  const edit = async () => { const c = current(); if (c && (await factDialog(c, person))) await load(); };
  body.addEventListener("click", (e) => { const tr = e.target.closest("tr"); if (tr) { sel = tr.dataset.id; markRow(body, sel); btns(); } });
  body.addEventListener("dblclick", (e) => { if (e.target.closest("tr")) edit(); });
  pane.querySelector("[data-a=add]").onclick = async () => { if (await factDialog(null, person)) await load(); };
  pane.querySelector("[data-a=edit]").onclick = edit;
  pane.querySelector("[data-a=del]").onclick = async () => {
    const c = current(); if (!c || c.owner === "marriage") return;
    if (!(await askConfirm(t("fact.delete"), esc(t("fact.deleteAsk", { kind: eventLabel(c.kind), date: c.date })), t("btn.delTreeShort"), true))) return;
    await call("delete_event", { id: c.id }); await load();
  };
  return load();
}

// ---------- markers next to dates (Basic data) ----------
// "certificate" = a record exists among the files (the file exists on disk); "source" = the fact has a source. A tooltip explains the meaning.
function applyBadges(ov, v) {
  const set = (which, badge) => {
    const el = ov.querySelector(`[data-badge="${which}"]`);
    if (!el) return;
    el.textContent = badge === "certificate" ? t("badge.certificate") : badge === "source" ? t("badge.source") : "";
    el.title = badge === "certificate" ? t("badge.certificateTip") : badge === "source" ? t("badge.sourceTip") : "";
  };
  set("birth", v.birth_badge); set("death", v.death_badge);
}
async function refreshBadges(ov, personId) {
  try { applyBadges(ov, await invoke("list_facts", { personId })); } catch { /* znaczniki są dodatkiem, brak nie przeszkadza */ }
}
