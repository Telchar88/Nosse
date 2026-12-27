// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// The people list and the person form (basic data).

// ---------- people ----------
async function loadPersons() {
  state.persons = state.treeId ? await call("list_persons", { treeId: state.treeId }) : [];
  // Parents' first names computed once per tree load (the list filter does not query the database).
  state.parents = {};
  if (state.treeId) { try { for (const p of await invoke("parent_names", { treeId: state.treeId })) state.parents[p.person_id] = p; } catch { /* the columns stay empty */ } }
  if (!state.persons.some((p) => p.id === state.selectedId)) state.selectedId = null;
  const on = !!state.treeId;
  for (const id of ["qLast", "qFirst", "btnAdd"]) $(id).disabled = !on;
  $("treeTitle").textContent = state.trees.find((x) => x.id === state.treeId)?.name ?? t("tree.choose");
  renderPersons();
  if (typeof updateTiles === "function") updateTiles();
  // Once per launch for a given tree: are there files in people's folders without a database record (e.g. added by Nosse Foto)?
  if (state.treeId && typeof registerFilesDialog === "function") setTimeout(() => { if (!dialogStack.length) registerFilesDialog(true); }, 600);
}
function filtered() {
  const ql = $("qLast").value.trim(), qf = $("qFirst").value.trim();
  return state.persons.filter((p) => (matchesPrefix(p.last_name, ql) || matchesPrefix(p.maiden_name, ql)) && matchesPrefix(p.first_name, qf));
}
function renderPersons() {
  const list = filtered();
  $("persons").innerHTML = list.map((p) => `<tr data-id="${p.id}" class="${p.id === state.selectedId ? "sel" : ""}">
    <td>${esc(p.last_name)} ${esc(p.first_name)}</td><td>${esc(p.maiden_name)}</td><td>${esc(state.parents[p.id]?.father)}</td><td>${esc(state.parents[p.id]?.mother)}</td>
    <td>${esc(p.birth_year ?? yearOf(p.birth_date))}</td><td>${esc(yearOf(p.death_date))}</td><td>${genderLabel[p.gender] ?? ""}</td></tr>`).join("");
  const empty = $("empty");
  empty.style.display = list.length ? "none" : "block";
  empty.textContent = !state.treeId ? t("empty.noTree")
    : state.persons.length ? t("empty.noMatch") : t("empty.emptyTree");
  const sel = !!state.selectedId;
  $("btnEdit").disabled = $("btnDel").disabled = !sel;
  $("status").textContent = state.treeId ? t("status.people", { n: state.persons.length }) + (list.length !== state.persons.length ? t("status.visible", { n: list.length }) : "") : "";
  setFooter();
}
let footerInfo = "";
function setFooter() { const s = $("status"); if (footerInfo) s.textContent += (s.textContent ? "   |   " : "") + footerInfo; }
$("qLast").oninput = $("qFirst").oninput = renderPersons;
$("persons").addEventListener("click", (e) => {
  const tr = e.target.closest("tr"); if (!tr) return;
  state.selectedId = tr.dataset.id; markRow($("persons"), state.selectedId);
  $("btnEdit").disabled = $("btnDel").disabled = false;
});
$("persons").addEventListener("dblclick", (e) => { if (e.target.closest("tr")) editPerson(); });
$("btnAdd").onclick = () => personForm(null);
const ctx = $("ctx");
const hideCtx = () => { ctx.style.display = "none"; };
document.addEventListener("click", hideCtx);
document.addEventListener("keydown", (e) => { if (e.key === "Escape") hideCtx(); });
window.addEventListener("blur", hideCtx);
function showCtx(e, html) {
  ctx.innerHTML = html;
  ctx.style.display = "block";
  ctx.style.left = Math.min(e.clientX, window.innerWidth - ctx.offsetWidth - 6) + "px";
  ctx.style.top = Math.min(e.clientY, window.innerHeight - ctx.offsetHeight - 6) + "px";
}
$("persons").addEventListener("contextmenu", (e) => {
  const tr = e.target.closest("tr"); if (!tr) return;
  e.preventDefault();
  state.selectedId = tr.dataset.id; markRow($("persons"), state.selectedId); $("btnEdit").disabled = $("btnDel").disabled = false;
  const items = [["edit", t("ctx.edit")], ["del", t("ctx.del")], ["research", t("m.research")], ["review", t("m.addReview")], null, ...Object.keys(RELATIONS).map((k) => [k, t("fam.addTitle", { rel: relLabel(k).toLowerCase() })])];
  showCtx(e, items.map((i) => (i ? `<button data-act="${i[0]}">${esc(i[1])}</button>` : "<hr>")).join(""));
});
ctx.addEventListener("click", async (e) => {
  const button = e.target.closest("button");
  if (button?.dataset.defaultTree) { await setDefaultTree(button.dataset.defaultTree); return; }
  const act = button?.dataset.act; if (!act) return;
  const p = state.persons.find((x) => x.id === state.selectedId); if (!p) return;
  if (act === "edit") personForm(p);
  else if (act === "del") $("btnDel").click();
  else if (act === "research") personForm(p, { tab: "research" });
  else if (act === "review") addToReviewDialog(p);
  else { await addRelativeFlow(p, act); await loadPersons(); }
});
$("btnEdit").onclick = editPerson;
function editPerson() { const p = state.persons.find((x) => x.id === state.selectedId); if (p) personForm(p); }
$("btnDel").onclick = async () => {
  const p = state.persons.find((x) => x.id === state.selectedId); if (!p) return;
  const ok = await askConfirm(t("per.delTitle"), t("per.delAsk", { name: `${esc(p.last_name)} ${esc(p.first_name)}` }), t("common.delete"), true);
  if (!ok) return;
  const deleted = await call("remove_person", { treeId: state.treeId, personId: p.id });
  toast(t(deleted ? "per.deleted" : "per.detached"));
  await loadPersons();
};

// ---------- the person form ----------
// Fields of the "Basic data" tab. Kinds: gender, date (DateEntry), year, addr (street|house no.|flat no. in one row),
// country / voiv (a text field with suggestions: any entry stays, nothing is enforced), full, notes. Labels = i18n keys.
const FIELDS = [
  ["last_name", "f.last"], ["first_name", "f.first"], ["maiden_name", "f.maiden"], ["gender", "f.gender", "gender"],
  ["#", "sec.birth"],
  ["birth_date", "f.birthDate", "date"], ["birth_year", "f.birthYear", "year"],
  ["birth_place", "f.birthPlace", "full"],
  ["birth_street|birth_house_number|birth_flat_number", "f.address", "addr"],
  ["birth_country", "f.country", "country"], ["birth_voivodeship", "f.voiv", "voiv"],
  ["#", "sec.death"],
  ["death_date", "f.deathDate", "date"], ["death_place", "f.deathPlace"],
  ["death_street|death_house_number|death_flat_number", "f.address", "addr"],
  ["death_country", "f.country", "country"], ["death_voivodeship", "f.voiv", "voiv"], ["death_cemetery", "f.cemetery", "full"],
  ["#", "sec.notes"], ["notes", "sec.notes", "notes"],
];
const COUNTRIES = ["Polska", "Ukraina", "Białoruś", "Litwa", "Łotwa", "Niemcy", "Austria", "Czechy", "Słowacja", "Węgry", "Rosja", "Rumunia", "Mołdawia", "Francja", "Wielka Brytania", "USA", "Inny"]; // i18n-ignore: stored data values
const VOIVODESHIPS = ["dolnośląskie", "kujawsko-pomorskie", "lubelskie", "lubuskie", "łódzkie", "małopolskie", "mazowieckie", "opolskie", "podkarpackie", "podlaskie", "pomorskie", "śląskie", // i18n-ignore: stored data values
  "świętokrzyskie", "warmińsko-mazurskie", "wielkopolskie", "zachodniopomorskie", "lwowskie", "stanisławowskie", "tarnopolskie", "wołyńskie", "poleskie", "nowogródzkie", "wileńskie"]; // i18n-ignore: stored data values
function fieldHtml([key, labelKey, kind]) {
  const label = esc(t(labelKey));
  if (key === "#") return `<div class="section">${label}</div>`;
  if (kind === "gender") return `<div><label>${label}</label><select data-k="${key}"><option value="Unknown">${esc(t("g.unknown"))}</option><option value="Male">${esc(t("g.male"))}</option><option value="Female">${esc(t("g.female"))}</option></select></div>`;
  if (kind === "notes") return `<div class="full"><textarea data-k="${key}" aria-label="${label}"></textarea></div>`;
  if (kind === "year") return `<div><label>${label}</label><input data-k="${key}" type="number" min="1000" max="2199"><div class="hint" data-yearhint></div></div>`;
  if (kind === "date") return `<div><label>${label}<span class="badge" data-badge="${key === "birth_date" ? "birth" : "death"}"></span></label><input type="hidden" data-k="${key}"><div class="dateentry" data-date="${key}"></div></div>`;
  if (kind === "addr") {
    const [street, house, flat] = key.split("|");
    return `<div class="full"><label>${label}</label><div class="addr"><input data-k="${street}" placeholder="${esc(t("f.street"))}">
      <input data-k="${house}" class="narrow" placeholder="${esc(t("f.house"))}"><input data-k="${flat}" class="narrow" placeholder="${esc(t("f.flat"))}"></div></div>`;
  }
  if (kind === "country") return `<div><label>${label}</label><input data-k="${key}" list="dlCountries"></div>`;
  if (kind === "voiv") return `<div><label>${label}</label><input data-k="${key}" list="dlVoiv"></div>`;
  return `<div class="${kind === "full" ? "full" : ""}"><label>${label}</label><input data-k="${key}"></div>`;
}
const placeLists = () => `<datalist id="dlCountries">${COUNTRIES.map((c) => `<option value="${esc(c)}">`).join("")}</datalist><datalist id="dlVoiv">${VOIVODESHIPS.map((c) => `<option value="${esc(c)}">`).join("")}</datalist>`;// ---------- miejsca zamieszkania ----------
const REASON_KEYS = ["Unknown", "Birth", "Marriage", "Work", "War", "Education", "Family", "Other"];
const reasonLabel = (k) => (REASON_KEYS.includes(k) ? t("res.reason." + k) : k);
const formatAddress = (r) => [[r.street, r.house_number].filter(Boolean).join(" "), r.flat_number && `m. ${r.flat_number}`].filter(Boolean).join(" ");
const hasCoords = (r) => r.latitude != null && r.longitude != null;

function residencesPane(ov, personId) {
  const pane = ov.querySelector('[data-pane="places"]');
  pane.innerHTML = `<div class="minitable"><table><thead><tr><th>${esc(t("res.colCity"))}</th><th>${esc(t("res.colAddress"))}</th><th>${esc(t("res.colCountry"))}</th><th>${esc(t("res.colFrom"))}</th><th>${esc(t("res.colTo"))}</th><th>${esc(t("res.colReason"))}</th><th>${esc(t("res.colMap"))}</th></tr></thead>
    <tbody></tbody></table><div class="empty" style="display:none;padding:18px">${esc(t("res.empty"))}</div></div>
    <div class="btnrow"><button data-a="add" class="primary">${esc(t("common.add"))}</button><button data-a="edit">${esc(t("common.edit"))}</button><button data-a="del" class="danger">${esc(t("common.delete"))}</button>
    <span class="spacer"></span><button data-a="map">${esc(t("res.mapBtn"))}</button></div>`;
  const body = pane.querySelector("tbody"), empty = pane.querySelector(".empty");
  let list = [], sel = null;
  const draw = () => {
    body.innerHTML = list.map((r) => `<tr data-id="${r.id}" class="${r.id === sel ? "sel" : ""}"><td>${esc(r.city)}</td><td>${esc(formatAddress(r))}</td><td>${esc(r.country)}</td>
      <td>${esc(r.date_from)}</td><td>${esc(r.date_to)}</td><td>${esc(reasonLabel(r.reason))}</td><td>${hasCoords(r) ? '<span class="ok">✓</span>' : ""}</td></tr>`).join("");
    empty.style.display = list.length ? "none" : "block";
    btns();
  };
  const btns = () => { for (const a of ["edit", "del"]) pane.querySelector(`[data-a=${a}]`).disabled = !sel; };
  const load = async () => { list = await call("list_residences", { personId }); if (!list.some((r) => r.id === sel)) sel = null; draw(); };
  const current = () => list.find((r) => r.id === sel);
  body.addEventListener("click", (e) => { const tr = e.target.closest("tr"); if (tr) { sel = tr.dataset.id; markRow(body, sel); btns(); } });
  body.addEventListener("dblclick", async (e) => { if (e.target.closest("tr") && current()) { await residenceDialog(personId, current()); load(); } });
  pane.querySelector("[data-a=add]").onclick = async () => { await residenceDialog(personId, null); load(); };
  pane.querySelector("[data-a=edit]").onclick = async () => { if (current()) { await residenceDialog(personId, current()); load(); } };
  pane.querySelector("[data-a=del]").onclick = async () => {
    const r = current(); if (!r) return;
    if (!(await askConfirm(t("res.delTitle"), t("res.delAsk", { name: esc(r.city || formatAddress(r)) }), t("common.delete"), true))) return;
    await call("delete_residence", { id: r.id }); load();
  };
  pane.querySelector("[data-a=map]").onclick = () => migrationMap(list);
  return load();
}

async function residenceDialog(personId, existing) {
  const base = existing ?? { id: crypto.randomUUID(), person_id: personId, street: "", house_number: "", flat_number: "", city: "", region: "", country: "",
    latitude: null, longitude: null, date_from: "", date_to: "", reason: "Unknown", reason_details: "", notes: "", source_id: null };
  // The source field (from facts.js); we fetch the source name only when the place has one.
  let srcName = "";
  if (base.source_id) { try { srcName = ((await invoke("list_sources")).find((x) => x.id === base.source_id) || {}).name || ""; } catch { /* the source name is simply not shown */ } }
  const src = sourceField(base.source_id, srcName, personId);
  const f = (k, label, cls = "") => `<div class="${cls}"><label>${label}</label><input data-k="${k}"></div>`;
  const body = `<div class="grid">
      ${f("city", esc(t("res.colCity")))}${f("country", esc(t("res.colCountry")))}
      ${f("street", esc(t("res.fStreet")))}${f("region", esc(t("res.fRegion")))}
      ${f("house_number", esc(t("res.fHouse")))}${f("flat_number", esc(t("res.fFlat")))}
      <div><label>${esc(t("res.from"))}</label><input type="hidden" data-k="date_from"><div class="dateentry" data-date="date_from"></div></div>
      <div><label>${esc(t("res.to"))}</label><input type="hidden" data-k="date_to"><div class="dateentry" data-date="date_to"></div></div>
      <div><label>${esc(t("res.reason"))}</label><select data-k="reason">${REASON_KEYS.map((k) => `<option value="${k}">${esc(reasonLabel(k))}</option>`).join("")}</select></div>
      <div><label>${esc(t("res.details"))}</label><input data-k="reason_details"></div>
      <div class="full"><label>${esc(t("res.notes"))}</label><textarea data-k="notes" style="min-height:60px"></textarea></div>
      <div class="full" id="resSrc"></div>
      <div class="section">${esc(t("res.mapSection"))}</div>
      <div><label>${esc(t("res.lat"))}</label><input data-k="latitude" inputmode="decimal" placeholder="${esc(t("res.latPh"))}"></div>
      <div><label>${esc(t("res.lon"))}</label><input data-k="longitude" inputmode="decimal" placeholder="${esc(t("res.lonPh"))}"></div>
      <div class="full btnrow"><button id="geoBtn">${esc(t("res.geoBtn"))}</button><span class="hint" id="geoMsg"></span></div>
      <div class="full" id="geoPick" style="display:none"><label>${esc(t("res.hits"))}</label><select id="geoSel"></select></div></div>`;
  let hits = [];
  const res = await openDialog({
    title: t(existing ? "res.titleEdit" : "res.titleNew"), bodyHtml: body,
    onOpen: (ov) => {
      for (const el of ov.querySelectorAll("[data-k]")) el.value = base[el.dataset.k] ?? "";
      ov.querySelectorAll("[data-date]").forEach((box) => DateEntry.attach(box, ov.querySelector(`[data-k="${box.dataset.date}"]`)));
      ov.querySelector("#resSrc").appendChild(src.el);
      const val = (k) => ov.querySelector(`[data-k=${k}]`).value;
      const setCoords = (h) => { ov.querySelector('[data-k=latitude]').value = h.lat; ov.querySelector('[data-k=longitude]').value = h.lon; };
      ov.querySelector("#geoSel").onchange = (e) => setCoords(hits[e.target.value]);
      ov.querySelector("#geoBtn").onclick = async () => {
        const msg = ov.querySelector("#geoMsg"); msg.textContent = t("res.searching");
        try {
          hits = await invoke("geocode_address", { street: val("street"), houseNumber: val("house_number"), city: val("city"), region: val("region"), country: val("country") });
        } catch (e) { msg.textContent = ""; toast(String(e), true); return; }
        if (!hits.length) { msg.textContent = t("res.nothing"); ov.querySelector("#geoPick").style.display = "none"; return; }
        msg.textContent = hits.length === 1 ? t("res.found1") : t("res.foundN", { n: hits.length });
        ov.querySelector("#geoSel").innerHTML = hits.map((h, i) => `<option value="${i}">${esc(h.display_name)}</option>`).join("");
        ov.querySelector("#geoPick").style.display = hits.length > 1 ? "block" : "none";
        setCoords(hits[0]);
      };
    },
    buttons: [{ id: "no", label: t("common.cancel") }, { id: "ok", label: t("common.save"), cls: "primary",
      collect: (ov) => {
        const r = { ...base };
        for (const el of ov.querySelectorAll("[data-k]")) r[el.dataset.k] = el.value.trim();
        for (const k of ["latitude", "longitude"]) {
          const txt = String(r[k]).replace(",", ".");
          r[k] = txt === "" ? null : Number(txt);
          if (r[k] !== null && !Number.isFinite(r[k])) { toast(t("res.coordNum"), true); return undefined; }
        }
        if ((r.latitude === null) !== (r.longitude === null)) { toast(t("res.coordBoth"), true); return undefined; }
        r.source_id = src.get();
        return r;
      },
      action: (r) => call("save_residence", { residence: r }) }],
  });
  return res && res !== "no";
}
