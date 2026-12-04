// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// The ancestor coverage map (read-only): the selected person's ancestors in Ahnentafel numbering and the level of documentation of
// birth, the parents' wedding and death: a record among the files > a source on the fact > just a date > nothing. Gaps (unknown ancestors) are gray.

async function coverageDialog() {
  const person = state.persons.find((p) => p.id === state.selectedId);
  if (!person) { toast(t("cov.selectPerson"), true); return; }
  const lvl = { certificate: t("cov.certificate"), source: t("cov.source"), date: t("cov.date"), none: t("cov.none"), na: "–" };
  const name = `${person.last_name} ${person.first_name}`.trim();
  await openDialog({
    title: t("cov.title", { name }), wide: true, fixed: true,
    bodyHtml: `<div class="btnrow" style="margin-bottom:8px"><label>${esc(t("cov.generations"))}</label><select id="covGen" style="width:auto">${Array.from({ length: 12 }, (_, i) => `<option value="${i + 1}" ${i === 5 ? "selected" : ""}>${i + 1}</option>`).join("")}</select>
        <span class="spacer"></span><button type="button" id="covCopy">${esc(t("cov.copy"))}</button></div>
      <div id="covSummary" class="hint" style="margin-bottom:8px;white-space:pre-line"></div>
      <div class="minitable" style="max-height:none"><table><thead><tr><th>${esc(t("cov.nr"))}</th><th>${esc(t("cov.gen"))}</th><th>${esc(t("chk.person"))}</th><th>${esc(t("cov.birth"))}</th><th>${esc(t("cov.marriage"))}</th><th>${esc(t("cov.death"))}</th></tr></thead><tbody id="covBody"></tbody></table></div>
      <div class="hint" style="margin-top:6px">${esc(t("cov.hint"))}</div>`,
    onOpen: (ov) => {
      let rows = [];
      const body = ov.querySelector("#covBody");
      const documented = (l) => l === "certificate" || l === "source";
      const cell = (l) => `<td class="cov-${l}">${esc(lvl[l])}</td>`;
      const summary = () => {
        const gens = {};
        for (const r of rows) {
          const g = (gens[r.generation] ??= { total: 0, known: 0, facts: 0, doc: 0 });
          g.total++;
          if (!r.person_id) continue;
          g.known++;
          const facts = [r.birth, r.death];
          if (r.number >= 2 && r.number % 2 === 0) facts.push(r.marriage); // a couple's wedding is counted once (the father's row)
          for (const f of facts) { if (f === "na") continue; g.facts++; if (documented(f)) g.doc++; }
        }
        const lines = Object.entries(gens).map(([g, v]) => t("cov.line", { g, k: v.known, n: v.total, d: v.doc, f: v.facts, p: v.facts ? Math.round((100 * v.doc) / v.facts) : 0 }));
        const all = Object.values(gens).reduce((a, v) => ({ f: a.f + v.facts, d: a.d + v.doc }), { f: 0, d: 0 });
        lines.push(t("cov.total", { d: all.d, f: all.f, p: all.f ? Math.round((100 * all.d) / all.f) : 0 }));
        return lines.join("\n");
      };
      const draw = () => {
        body.innerHTML = rows.map((r) => r.person_id
          ? `<tr data-id="${r.person_id}"><td>${r.number}</td><td>${r.generation}</td><td>${esc(r.name)}</td>${cell(r.birth)}${cell(r.marriage)}${cell(r.death)}</tr>`
          : `<tr class="cov-gap"><td>${r.number}</td><td>${r.generation}</td><td colspan="4">${esc(t("cov.gap"))}</td></tr>`).join("");
        ov.querySelector("#covSummary").textContent = summary();
      };
      const load = async () => { rows = await call("ancestor_coverage", { personId: person.id, generations: +ov.querySelector("#covGen").value }); draw(); };
      ov.querySelector("#covGen").onchange = load;
      ov.querySelector("#covCopy").onclick = async () => {
        const text = [t("cov.title", { name }), summary(), "", ["Nr", t("cov.gen"), t("chk.person"), t("cov.birth"), t("cov.marriage"), t("cov.death")].join("\t"),
          ...rows.map((r) => [r.number, r.generation, r.person_id ? r.name : t("cov.gap"), lvl[r.birth], lvl[r.marriage], lvl[r.death]].join("\t"))].join("\n");
        try { await navigator.clipboard.writeText(text); toast(t("cov.copied")); } catch { toast(t("cov.copyFail"), true); }
      };
      body.addEventListener("dblclick", async (e) => {
        const tr = e.target.closest("tr[data-id]"); if (!tr) return;
        const p = await call("get_person", { id: tr.dataset.id });
        if (p) await personForm(p);
      });
      load();
    },
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
  });
}
