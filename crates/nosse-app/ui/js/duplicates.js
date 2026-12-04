// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// The "Possible duplicate people" window: the results of Db::possible_duplicates for the current tree (read-only).
// Merging (irreversible) is a separate step; here we show candidates and let you open each person.

async function duplicatesDialog() {
  if (!state.treeId) { toast(t("def.none"), true); return; }
  const tree = state.trees.find((x) => x.id === state.treeId);
  const conf = { high: t("dup.high"), medium: t("dup.medium"), low: t("dup.low") };
  await openDialog({
    title: t("dup.title", { name: tree?.name ?? "" }), wide: true, fixed: true,
    bodyHtml: `<div class="hint" id="dupSummary" style="margin-bottom:8px"></div><div id="dupList"></div><div class="hint" style="margin-top:8px">${esc(t("dup.hint"))}</div>`,
    onOpen: (ov) => {
      const host = ov.querySelector("#dupList");
      let groups = [];
      const draw = () => {
        const n = (c) => groups.filter((g) => g.confidence === c).length;
        ov.querySelector("#dupSummary").textContent = groups.length ? t("dup.summary", { h: n("high"), m: n("medium"), l: n("low") }) : t("dup.none");
        host.innerHTML = groups.map((g, gi) => `<div class="minitable" style="max-height:none;margin-bottom:10px"><table><thead><tr>
            <th colspan="5" style="text-transform:none;font-size:13px">${esc(conf[g.confidence])} — ${esc(g.people[0].name)} ×${g.people.length}${g.warning ? ` <span style="color:#b7791f">⚠ ${esc(t("dup." + g.warning))}</span>` : ""}</th><th style="text-align:right"><button type="button" data-merge="${gi}">${esc(t("mg.button"))}</button></th></tr></thead><tbody>
          ${g.people.map((p, pi) => `<tr data-g="${gi}" data-p="${pi}"><td>${esc(p.name)}</td><td>${esc(p.maiden_name)}</td><td>${esc(p.birth_date)}</td><td>${esc(p.death_date)}</td><td>${esc(p.birth_place)}</td>
            <td class="hint">${esc(t("dup.counts", { r: p.relations, f: p.files }))}</td></tr>`).join("")}</tbody></table></div>`).join("");
      };
      const load = async () => { groups = await call("possible_duplicates", { treeId: state.treeId }); draw(); };
      host.addEventListener("click", async (e) => {
        const b = e.target.closest("[data-merge]"); if (!b) return;
        if (await mergeDialog(groups[+b.dataset.merge])) { await loadPersons(); await load(); }
      });
      host.addEventListener("dblclick", async (e) => {
        const tr = e.target.closest("tr[data-g]"); if (!tr) return;
        const person = await call("get_person", { id: groups[+tr.dataset.g].people[+tr.dataset.p].id });
        if (person) { await personForm(person); await load(); }
      });
      load();
    },
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
  });
}

// ---------- merging a group of duplicates ----------
// You pick the record to KEEP (by default the one with the most links); the others are merged into it. For each
// merged one we show an EXACT preview (the operation is run as a trial and rolled back). A database backup is made before merging.
async function mergeDialog(group) {
  const people = group.people;
  const label = (key, prefix) => tv(prefix + key) ?? key;
  const describe = (rep, removed) => {
    const L = [];
    if (rep.filled_fields.length) L.push(t("mg.fill", { f: rep.filled_fields.map((f) => label(f, "mg.f.")).join(", ") }));
    if (rep.notes_appended) L.push(t("mg.notes"));
    if (rep.trees_moved || rep.trees_dropped) L.push(t("mg.trees", { m: rep.trees_moved, d: rep.trees_dropped }));
    if (rep.relationships_moved) L.push(t("mg.rels", { n: rep.relationships_moved, m: rep.relationships_merged, s: rep.self_relations_removed }));
    for (const [table, n] of rep.moved) L.push(t("mg.moved", { t: label(table, "mg.t."), n }));
    if (rep.media_duplicates_dropped) L.push(t("mg.mediaDup", { n: rep.media_duplicates_dropped }));
    if (rep.participants_repointed) L.push(t("mg.participants", { n: rep.participants_repointed }));
    for (const w of rep.warnings) { const [kind, vals] = w.split(":"); const [a, b] = vals.split("|"); L.push("⚠ " + t("mg.warn." + kind, { a, b })); }
    return `${t("mg.removed", { name: removed.name, date: removed.birth_date || "—" })}\n${L.length ? "  • " + L.join("\n  • ") : "  • " + t("mg.nothing")}`;
  };
  const res = await openDialog({
    title: t("mg.title", { name: people[0].name }), wide: true,
    bodyHtml: `<div class="hint" style="margin-bottom:8px">${esc(t("mg.pick"))}</div>
      <div id="mgPeople">${people.map((p, i) => `<label class="radios" style="display:flex;margin:4px 0"><input type="radio" name="mgKeep" value="${i}" ${i === 0 ? "checked" : ""}> <b>${esc(p.name)}</b>&nbsp;${esc(p.birth_date)} ${esc(p.birth_place)} <span class="hint">&nbsp;${esc(t("dup.counts", { r: p.relations, f: p.files }))}</span></label>`).join("")}</div>
      <div class="section" style="margin-top:10px">${esc(t("mg.preview"))}</div>
      <div class="tl-detail" id="mgPreview" style="height:260px;margin-top:6px"></div>
      <div class="hint" style="margin-top:8px">${esc(t("mg.safety"))}</div>`,
    onOpen: (ov) => {
      const box = ov.querySelector("#mgPreview");
      const keepIdx = () => +ov.querySelector('input[name="mgKeep"]:checked').value;
      const show = async () => {
        box.textContent = "…";
        const keep = people[keepIdx()];
        try {
          const parts = [];
          for (const p of people.filter((_, i) => i !== keepIdx())) parts.push(describe(await invoke("merge_preview", { keep: keep.id, remove: p.id }), p));
          box.textContent = parts.join("\n\n");
        } catch (e) { box.textContent = String(e); }
      };
      ov.querySelectorAll('input[name="mgKeep"]').forEach((r) => (r.onchange = show));
      show();
      ov.__keep = () => people[keepIdx()];
    },
    // "Cancel" is the highlighted (default) action, and the merge is red and separate: the default is "No".
    buttons: [{ id: "no", label: t("cancel"), cls: "primary" },
      { id: "ok", label: t("mg.confirm"), cls: "danger", collect: (ov) => ov.__keep().id,
        action: async (keepId) => {
          const removes = people.filter((p) => p.id !== keepId).map((p) => p.id);
          const reports = await call("merge_persons", { keep: keepId, removes });
          toast(t("mg.done", { n: reports.length }));
        } }],
  });
  return res !== null && res !== "no";
}