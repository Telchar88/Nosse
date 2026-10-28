// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Kalendarium osoby: jedna chronologiczna lista życia złożona z danych rozrzuconych po zakładkach
// (urodzenie, zgon, cmentarz z „Danych podstawowych”, fakty z życia, miejsca zamieszkania, małżeństwa, narodziny dzieci).
// TYLKO DO CZYTANIA (nie może zepsuć danych). Dane podstawowe czytane z formularza (także niezapisane), reszta z bazy.

async function timelinePane(ov, person) {
  const pane = ov.querySelector('[data-pane="timeline"]');
  pane.innerHTML = `<div class="hint">…</div>`;
  const v = (k) => (ov.querySelector(`[data-k="${k}"]`)?.value ?? "").trim();
  const addr = (street, house, flat) => formatAddress({ street, house_number: house, flat_number: flat });
  const join = (...a) => a.map((x) => (x || "").trim()).filter(Boolean).join(", ");

  const [facts, residences, family] = await Promise.all([
    call("list_facts", { personId: person.id }), call("list_residences", { personId: person.id }), call("get_family", { personId: person.id }),
  ]);
  const rows = [];
  const add = (date, what, place, detail, extra = {}) => rows.push({ date: date || "", what, place: place || "", detail: detail || "", ...extra });

  if (v("birth_date") || v("birth_place") || v("birth_year")) {
    add(v("birth_date") || v("birth_year"), t("tl.birth"), join(v("birth_place"), addr(v("birth_street"), v("birth_house_number"), v("birth_flat_number")), v("birth_country")), "");
  }
  const deathDetail = v("death_cemetery") ? `${t("f.cemetery")}: ${v("death_cemetery")}` : "";
  if (v("death_date") || v("death_place") || deathDetail) {
    add(v("death_date"), t("tl.death"), join(v("death_place"), addr(v("death_street"), v("death_house_number"), v("death_flat_number")), v("death_country")), deathDetail);
  }
  const lines = (...a) => a.map((x) => (x || "").trim()).filter(Boolean).join("\n\n");
  for (const f of facts.facts) {
    const parts = f.participants.map((p) => `${tv("role." + p.role) ?? p.role}: ${p.name}`).join("; ");
    const detail = lines(f.notes, parts, f.source_name ? `${t("src.label")}: ${f.source_name}` : "");
    if (f.owner === "marriage") add(f.date, `${eventLabel("Marriage")} — ${f.other_person?.name ?? ""}`, f.place, detail, { cls: "tl-marriage" });
    else add(f.date, eventLabel(f.kind), f.place, detail);
  }
  for (const r of residences) {
    add(r.date_from || (r.year_from ? String(r.year_from) : ""), t("tl.residence"),
      join(addr(r.street, r.house_number, r.flat_number), r.city, r.region, r.country),
      lines(join(REASONS[r.reason] && r.reason !== "Unknown" ? REASONS[r.reason] : "", r.reason_details, r.date_to ? `${t("res.to")}: ${r.date_to}` : ""), r.notes));
  }
  for (const m of family.filter((x) => x.role === "child")) {
    const c = m.person;
    add(c.birth_date || (c.birth_year ? String(c.birth_year) : ""), t("tl.childBorn", { name: `${c.first_name} ${c.last_name}`.trim() }), c.birth_place, "");
  }

  rows.sort((a, b) => DateEntry.sortKey(a.date) - DateEntry.sortKey(b.date)); // stabilne: bez daty na końcu
  // Wiersze mają STAŁĄ wysokość (długi tekst przycięty), a pełna treść zaznaczonego wiersza jest w polu poniżej.
  pane.innerHTML = `<div class="minitable fixedrows" style="max-height:250px"><table><colgroup><col style="width:20%"><col style="width:32%"><col style="width:48%"></colgroup>
    <thead><tr><th>${esc(t("fact.date"))}</th><th>${esc(t("tl.event"))}</th><th>${esc(t("fact.place"))}</th></tr></thead><tbody>
    ${rows.map((r, i) => `<tr data-i="${i}" data-id="${i}" class="${r.cls || ""}"><td title="${esc(r.date)}">${esc(r.date)}</td><td title="${esc(r.what)}">${esc(r.what)}${r.detail ? " ¶" : ""}</td><td title="${esc(r.place)}">${esc(r.place)}</td></tr>`).join("")
      || `<tr><td colspan="3" class="hint">${esc(t("tl.none"))}</td></tr>`}</tbody></table></div>
    <div class="tl-detail" id="tlDetail"></div>
    <div class="hint" style="margin-top:6px">${esc(t("tl.hint"))}</div>`;
  const box = pane.querySelector("#tlDetail"), body = pane.querySelector("tbody");
  const show = (i) => {
    const r = rows[i];
    markRow(body, String(i));
    box.innerHTML = r ? `<div class="tl-head">${esc(join(r.date, r.what, r.place))}</div>${esc(r.detail || t("tl.noDetail"))}` : `<span class="hint">${esc(t("tl.pick"))}</span>`;
  };
  body.addEventListener("click", (e) => { const tr = e.target.closest("tr[data-i]"); if (tr) show(+tr.dataset.i); });
  const firstWithDetail = rows.findIndex((r) => r.detail);
  show(firstWithDetail >= 0 ? firstWithDetail : rows.length ? 0 : -1);
}