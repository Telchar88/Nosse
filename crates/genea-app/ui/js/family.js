// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Genea - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Family and the further tabs of the person form.

// ---------- the person form ----------
// ---------- rodzina ----------
const RELATIONS = {
  father: { gender: "Male" }, mother: { gender: "Female" },
  husband: { gender: "Male" }, wife: { gender: "Female" },
  son: { gender: "Male" }, daughter: { gender: "Female" },
};
const relLabel = (k) => t("rel." + k);
function roleLabel(m) {
  const g = m.person.gender;
  if (m.role === "parent") return t(g === "Male" ? "rel.father" : g === "Female" ? "rel.mother" : "rel.parent");
  if (m.role === "spouse") return t(g === "Male" ? "rel.husband" : g === "Female" ? "rel.wife" : "rel.spouse");
  return t(g === "Male" ? "rel.son" : g === "Female" ? "rel.daughter" : "rel.child");
}
const lifeYears = (p) => { const b = p.birth_year ?? yearOf(p.birth_date), d = yearOf(p.death_date); return b || d ? `${b || "?"}–${d}` : ""; };

// A picker window: who the relative is, a new or existing person, the child's other parent.
function relativeDialog(person, fam, preset) {
  const spouses = fam.filter((m) => m.role === "spouse");
  const body = `${preset ? "" : `<div class="field"><label>${esc(t("fam.whoIs", { name: `${person.last_name} ${person.first_name}` }))}</label>
      <select id="relSel">${Object.entries(RELATIONS).map(([k, v]) => `<option value="${k}">${esc(relLabel(k))}</option>`).join("")}</select></div>`}
    <div class="field radios" style="margin-top:12px"><label style="margin-bottom:6px">${esc(t("fam.person"))}</label>
      <label><input type="radio" name="mode" value="new" checked> ${esc(t("fam.new"))}</label>
      <label><input type="radio" name="mode" value="existing"> ${esc(t("fam.existing"))}</label></div>
    <div class="field" id="otherRow" style="margin-top:12px;display:none"><label>${esc(t("fam.otherParent"))}</label>
      <select id="otherSel"><option value="">${esc(t("fam.otherUnknown"))}</option>${spouses.map((m) => `<option value="${m.person.id}">${esc(m.person.last_name)} ${esc(m.person.first_name)}</option>`).join("")}</select></div>`;
  return openDialog({
    title: preset ? t("fam.addTitle", { rel: relLabel(preset).toLowerCase() }) : t("fam.addGeneric"), bodyHtml: body,
    onOpen: (ov) => {
      const sync = () => {
        const rel = preset ?? ov.querySelector("#relSel").value;
        const isChild = rel === "son" || rel === "daughter";
        ov.querySelector("#otherRow").style.display = isChild ? "block" : "none";
        if (isChild && spouses.length === 1) ov.querySelector("#otherSel").value = spouses[0].person.id;
      };
      ov.querySelector("#relSel")?.addEventListener("change", sync); sync();
    },
    buttons: [{ id: "no", label: t("common.cancel") }, { id: "ok", label: t("common.next"), cls: "primary",
      collect: (ov) => ({ relation: preset ?? ov.querySelector("#relSel").value, mode: ov.querySelector("[name=mode]:checked").value,
        other: ov.querySelector("#otherSel").value || null }) }],
  });
}

// Picking an existing person from the current tree (with a search box).
async function pickPerson(excludeIds) {
  const pool = state.persons.filter((p) => !excludeIds.has(p.id));
  if (!pool.length) { toast(t("fam.noOthers"), true); return null; }
  const res = await openDialog({
    title: t("fam.pickTitle"), bodyHtml: `<div class="field"><label>${esc(t("fam.pickSearch"))}</label><input id="pickQ"></div>
      <select id="pickList" size="10" style="margin-top:10px"></select>`,
    onOpen: (ov) => {
      const list = ov.querySelector("#pickList"), q = ov.querySelector("#pickQ");
      const draw = () => {
        const t = q.value.trim();
        const rows = pool.filter((p) => !t || matchesPrefix(p.last_name, t) || matchesPrefix(p.maiden_name, t) || matchesPrefix(p.first_name, t));
        list.innerHTML = rows.map((p) => `<option value="${p.id}">${esc(p.last_name)} ${esc(p.first_name)}${lifeYears(p) ? " (" + lifeYears(p) + ")" : ""}</option>`).join("");
        if (rows.length) list.selectedIndex = 0;
      };
      q.oninput = draw; draw();
      list.ondblclick = () => ov.querySelector("[data-id=ok]").click();
    },
    buttons: [{ id: "no", label: t("common.cancel") }, { id: "ok", label: t("common.choose"), cls: "primary",
      collect: (ov) => ov.querySelector("#pickList").value || undefined }],
  });
  return res && res !== "no" ? res : null;
}

const prefillFor = (person, relation) => {
  const pre = { gender: RELATIONS[relation].gender };
  // the father's surname passes to the children; a wife usually bears her husband's surname
  if ((relation === "father") || ((relation === "son" || relation === "daughter") && person.gender === "Male")
      || (relation === "husband" && person.gender === "Female")) pre.last_name = person.last_name;
  return pre;
};

// Adds a relative (from the context menu or the Family tab). Returns true when something was added.
async function addRelativeFlow(person, preset) {
  const fam = await call("get_family", { personId: person.id });
  const choice = await relativeDialog(person, fam, preset);
  if (!choice || choice === "no") return false;
  const { relation, mode, other } = choice;
  if ((relation === "father" || relation === "mother") && fam.filter((m) => m.role === "parent").length >= 2) {
    toast(t("fam.twoParents"), true); return false;
  }
  const link = (rid) => call("link_relative", { personId: person.id, relativeId: rid, relation, otherParentId: other });
  if (mode === "existing") {
    const id = await pickPerson(new Set([person.id, ...fam.map((m) => m.person.id)]));
    if (!id) return false;
    await link(id); await loadPersons(); toast(t("fam.linked"));
    return true;
  }
  let done = false;
  await personForm(null, { prefill: prefillFor(person, relation), afterSave: async (saved) => { await link(saved.id); done = true; } });
  return done;
}

// Order: parents, spouses by wedding date, children by birth date (older first, no date at the end; stable).
const birthKey = (p) => { const k = DateEntry.sortKey(p.birth_date); return k !== Number.MAX_SAFE_INTEGER ? k : (p.birth_year ? p.birth_year * 10000 : k); };
function sortFamily(list) {
  const rank = { parent: 0, spouse: 1, child: 2 };
  const key = (m) => (m.role === "spouse" ? DateEntry.sortKey(m.date) : m.role === "child" ? birthKey(m.person) : 0);
  return list.map((m, i) => [m, i]).sort((a, b) => (rank[a[0].role] - rank[b[0].role]) || (key(a[0]) - key(b[0])) || (a[1] - b[1])).map((x) => x[0]);
}
function familyPane(ov, person, navigate) {
  const pane = ov.querySelector('[data-pane="family"]');
  pane.innerHTML = `<div class="minitable" style="max-height:300px"><table><thead><tr><th>${esc(t("fam.colRel"))}</th><th>${esc(t("fam.person"))}</th><th>${esc(t("fam.colYears"))}</th><th>${esc(t("fam.colWedding"))}</th></tr></thead><tbody></tbody></table>
    <div class="empty" style="display:none;padding:18px">${esc(t("fam.empty"))}</div></div>
    <div class="btnrow"><button data-a="add" class="primary">${esc(t("fam.addBtn"))}</button><button data-a="open">${esc(t("fam.openBtn"))}</button>
    <button data-a="marriage">${esc(t("fam.marriageBtn"))}</button><button data-a="del" class="danger">${esc(t("fam.delBtn"))}</button></div>
    <div class="hint" style="margin-top:6px">${esc(t("fam.hint"))}</div>`;
  const body = pane.querySelector("tbody"), empty = pane.querySelector(".empty");
  let list = [], sel = null;
  const current = () => list.find((m) => m.relationship_id === sel);
  const draw = () => {
    body.innerHTML = list.map((m) => `<tr data-id="${m.relationship_id}" class="${m.relationship_id === sel ? "sel" : ""}"><td>${roleLabel(m)}</td>
      <td>${esc(m.person.last_name)} ${esc(m.person.first_name)}</td><td>${esc(lifeYears(m.person))}</td>
      <td>${m.role === "spouse" ? esc([m.date, m.place].filter(Boolean).join(", ")) : ""}</td></tr>`).join("");
    empty.style.display = list.length ? "none" : "block";
    btns();
  };
  const btns = () => {
    pane.querySelector("[data-a=open]").disabled = pane.querySelector("[data-a=del]").disabled = !sel;
    pane.querySelector("[data-a=marriage]").disabled = current()?.role !== "spouse";
  };
  const load = async () => { list = sortFamily(await call("get_family", { personId: person.id })); if (!current()) sel = null; draw(); };
  body.addEventListener("click", (e) => { const tr = e.target.closest("tr"); if (tr) { sel = tr.dataset.id; markRow(body, sel); btns(); } });
  body.addEventListener("dblclick", (e) => { if (e.target.closest("tr") && current()) navigate(current().person.id); });
  pane.querySelector("[data-a=open]").onclick = () => current() && navigate(current().person.id);
  pane.querySelector("[data-a=add]").onclick = async () => { await addRelativeFlow(person, null); load(); };
  pane.querySelector("[data-a=del]").onclick = async () => {
    const m = current(); if (!m) return;
    if (!(await askConfirm(t("fam.delTitle"), t("fam.delAsk", { role: roleLabel(m).toLowerCase(), name: `${esc(m.person.last_name)} ${esc(m.person.first_name)}` }), t("common.delete"), true))) return;
    await call("unlink_relative", { relationshipId: m.relationship_id }); load();
  };
  pane.querySelector("[data-a=marriage]").onclick = async () => {
    const m = current(); if (!m || m.role !== "spouse") return;
    const r = await openDialog({
      title: t("fam.marriageTitle"), bodyHtml: `<div class="grid"><div><label>${esc(t("fam.weddingDate"))}</label><input data-k="date" placeholder="${esc(t("fam.weddingDatePh"))}"></div>
        <div><label>${esc(t("fam.weddingPlace"))}</label><input data-k="place"></div><div class="full"><label>${esc(t("fam.notes"))}</label><input data-k="notes"></div></div>`,
      onOpen: (ov2) => { for (const el of ov2.querySelectorAll("[data-k]")) el.value = m[el.dataset.k] ?? ""; },
      buttons: [{ id: "no", label: t("common.cancel") }, { id: "ok", label: t("common.save"), cls: "primary",
        collect: (ov2) => Object.fromEntries([...ov2.querySelectorAll("[data-k]")].map((el) => [el.dataset.k, el.value])),
        action: (v) => call("update_marriage", { relationshipId: m.relationship_id, date: v.date, place: v.place, notes: v.notes }) }],
    });
    if (r && r !== "no") load();
  };
  return load();
}

// ---------- the person form ----------
async function personForm(person, opts = {}) {
  const isNew = !person;
  const base = person ?? { id: crypto.randomUUID(), first_name: "", last_name: "", maiden_name: "", gender: "Unknown", birth_date: "", birth_year: null,
    birth_place: "", birth_country: "", birth_voivodeship: "", death_date: "", death_place: "", death_country: "", death_voivodeship: "", death_cemetery: "", notes: "",
    birth_street: "", birth_house_number: "", birth_flat_number: "", death_street: "", death_house_number: "", death_flat_number: "",
    ...(opts.prefill ?? {}) };
  const need = isNew ? `disabled title="${esc(t("pf.saveFirst"))}"` : "";
  const body = `<div class="tabs" style="margin:-8px -20px 12px">
      <button class="tab on" data-tab="basic">${esc(t("pf.tabBasic"))}</button>
      <button class="tab" data-tab="timeline" ${need}>${esc(t("tab.timeline"))}</button>
      <button class="tab" data-tab="family" ${need}>${esc(t("pf.tabFamily"))}</button>
      <button class="tab" data-tab="places" ${need}>${esc(t("pf.tabPlaces"))}</button>
      <button class="tab" data-tab="facts" ${need}>${esc(t("tab.facts"))}</button>
      <button class="tab" data-tab="research" ${need}>${esc(t("tab.research"))}</button>
      <button class="tab" data-tab="comments" ${need}>${esc(t("tab.comments"))}</button>
      <button class="tab" data-tab="files" ${need}>${esc(t("pf.tabFiles"))}</button></div>
    <div class="pane on" data-pane="basic"><div class="btnrow" style="margin-bottom:10px"><button type="button" data-search="search">${esc(t("search.web"))}</button><button type="button" data-search="grave">${esc(t("search.grave"))}</button></div><div class="grid">${FIELDS.map(fieldHtml).join("")}</div>${placeLists()}</div>
    <div class="pane" data-pane="timeline"></div><div class="pane" data-pane="family"></div><div class="pane" data-pane="places"></div><div class="pane" data-pane="facts"></div><div class="pane" data-pane="research"></div><div class="pane" data-pane="comments"></div><div class="pane" data-pane="files"></div>`;
  const sync = (ov) => {
    const date = ov.querySelector('[data-k="birth_date"]').value, yr = ov.querySelector('[data-k="birth_year"]');
    const y = yearOf(date);
    yr.disabled = !!y;
    if (y) yr.value = y;
    ov.querySelector("[data-yearhint]").textContent = y ? t("f.yearAuto") : t("f.yearManual");
  };
  const collect = (ov) => {
    const p = { ...base };
    for (const el of ov.querySelectorAll('[data-pane="basic"] [data-k]')) p[el.dataset.k] = el.value;
    p.birth_year = p.birth_year === "" || p.birth_year == null ? null : parseInt(p.birth_year, 10);
    if (!p.first_name.trim() && !p.last_name.trim()) { toast(t("pf.needName"), true); return undefined; }
    return p;
  };
  const isDirty = (ov) => [...ov.querySelectorAll('[data-pane="basic"] [data-k]')].some((el) => !el.disabled && el.value !== String(base[el.dataset.k] ?? ""));
  const persist = async (p) => {
    const r = await call("save_person", { treeId: state.treeId, person: p, isNew });
    state.selectedId = r.person.id;
    r.warnings.forEach((w) => toast(w, true));
    if (!r.warnings.length) toast(t(isNew ? "pf.added" : "pf.saved"));
    if (opts.afterSave) { try { await opts.afterSave(r.person); } catch (e) { toast(t("pf.linkFailed", { err: e }), true); } }
    return r.person;
  };
  let navTarget = null;
  const res = await openDialog({
    title: isNew ? t("pf.newPerson") : t("pf.edit", { name: `${base.last_name} ${base.first_name}` }), wide: true, fixed: true, cls: "person", bodyHtml: body,
    onOpen: (ov) => {
      for (const el of ov.querySelectorAll("[data-k]")) el.value = base[el.dataset.k] ?? "";
      ov.querySelectorAll("[data-date]").forEach((box) => DateEntry.attach(box, ov.querySelector(`[data-k="${box.dataset.date}"]`)));
      if (!isNew) refreshBadges(ov, base.id);
      ov.querySelectorAll("[data-search]").forEach((b) => (b.onclick = () => searchDialog(ov, b.dataset.search)));
      ov.querySelector('[data-k="birth_date"]').addEventListener("input", () => sync(ov));
      sync(ov);
      const navigate = async (id) => {
        if (isDirty(ov)) {
          const c = await askChoice(t("pf.unsavedTitle"), esc(t("pf.unsavedAsk")),
            [{ id: "cancel", label: t("common.cancel") }, { id: "discard", label: t("pf.discard") }, { id: "save", label: t("pf.saveGo"), cls: "primary" }]);
          if (c === "cancel" || c === null) return;
          if (c === "save") { const p = collect(ov); if (!p) return; try { await persist(p); } catch { return; } }
        }
        navTarget = id;
        ov.querySelector("[data-id=no]").click();
      };
      const inited = new Set();
      ov.querySelectorAll("[data-tab]").forEach((tab) => tab.addEventListener("click", () => {
        const name = tab.dataset.tab;
        ov.querySelectorAll("[data-tab]").forEach((t) => t.classList.toggle("on", t === tab));
        ov.querySelectorAll(".pane").forEach((p) => p.classList.toggle("on", p.dataset.pane === name));
        if (name === "family") familyPane(ov, base, navigate);          // refreshed on every entry
        else if (name === "timeline") timelinePane(ov, base);
        else if (name === "facts") factsPane(ov, base, (v) => applyBadges(ov, v));
        else if (name === "research") researchPane(ov, base);
        else if (name === "comments") commentsPane(ov, base);
        else if (name === "basic" && !isNew) refreshBadges(ov, base.id);
        else if (!inited.has(name) && name !== "basic") {
          inited.add(name);
          (name === "places" ? residencesPane : mediaPane)(ov, base.id);
        }
      }));
      // Opening straight on a chosen tab (the "Research…" menu): only AFTER the tab handling is attached.
      if (opts.tab && !isNew) ov.querySelector(`[data-tab="${opts.tab}"]`)?.click();
    },
    buttons: [{ id: "no", label: t("common.close") }, { id: "ok", label: t("common.save"), cls: "primary", collect, action: persist }],
  });
  if (navTarget) {
    const target = await call("get_person", { id: navTarget });
    if (target) await personForm(target);
  }
  await loadPersons();
}
