// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Importing people from GEDCOM and Excel (preview and save).

// ---------- importing people (GEDCOM / Excel) ----------
$("btnTemplate").onclick = async () => {
  const path = await window.__TAURI__.dialog.save({ title: t("imp.templateTitle"), defaultPath: t("imp.templateFile"), filters: [{ name: "Excel", extensions: ["xlsx"] }] });
  if (!path) return;
  await call("write_excel_template", { path });
  toast(t("imp.templateSaved"));
};

// Step 1: the source, file, target tree.
async function importSetup() {
  const chosen = { path: "" };
  const folderHtml = await folderFieldHtml("newTreeFolder");
  return openDialog({
    title: t("imp.title"), bodyHtml: `<div class="field radios"><label style="margin-bottom:6px">${esc(t("imp.kind"))}</label>
        <label><input type="radio" name="kind" value="gedcom" checked> GEDCOM (.ged)</label>
        <label><input type="radio" name="kind" value="excel"> Excel (.xlsx)</label></div>
      <div class="field" style="margin-top:12px"><label>${esc(t("imp.file"))}</label><div class="btnrow"><button id="pickFile">${esc(t("imp.pickFile"))}</button><span id="fileName" class="hint">${esc(t("imp.notChosen"))}</span></div></div>
      <div class="field" style="margin-top:12px"><label>${esc(t("imp.target"))}</label>
        <select id="treeSel">${state.trees.map((x) => `<option value="${x.id}">${esc(x.name)}</option>`).join("")}<option value="">${esc(t("imp.newTreeOpt"))}</option></select>
        <input id="newTree" placeholder="${esc(t("imp.newTreePh"))}" style="margin-top:8px;display:none"></div>
      <div id="newTreeFolderBox" style="display:none">${folderHtml}</div>
      <div class="hint" style="margin-top:10px">${esc(t("imp.previewHint"))}</div>`,
    onOpen: (ov) => {
      const treeSel = ov.querySelector("#treeSel"), nt = ov.querySelector("#newTree");
      if (state.treeId) treeSel.value = state.treeId;
      const sync = () => {
        nt.style.display = treeSel.value === "" ? "block" : "none";
        ov.querySelector("#newTreeFolderBox").style.display = treeSel.value === "" ? "block" : "none";
      };
      treeSel.onchange = sync; sync();
      ov.querySelector("#pickFile").onclick = async () => {
        const kind = ov.querySelector("[name=kind]:checked").value;
        const filters = kind === "gedcom" ? [{ name: "GEDCOM", extensions: ["ged", "gedcom"] }] : [{ name: "Excel", extensions: ["xlsx", "xlsm", "xls"] }];
        const path = await window.__TAURI__.dialog.open({ title: t("imp.pickTitle"), multiple: false, filters });
        if (path) { chosen.path = path; ov.querySelector("#fileName").textContent = path.split(/[\\/]/).pop(); }
      };
    },
    buttons: [{ id: "no", label: t("common.cancel") }, { id: "ok", label: t("imp.preview"), cls: "primary",
      collect: (ov) => {
        if (!chosen.path) { toast(t("imp.needFile"), true); return undefined; }
        const treeId = ov.querySelector("#treeSel").value || null, name = ov.querySelector("#newTree").value.trim();
        if (!treeId && !name) { toast(t("imp.needTreeName"), true); return undefined; }
        const newTreeFolder = treeId ? null : ov.querySelector("#newTreeFolder").value.trim() || null;
        return { kind: ov.querySelector("[name=kind]:checked").value, path: chosen.path, treeId, newTreeName: treeId ? null : name, newTreeFolder };
      } }],
  });
}

// Step 2: a preview with a choice of people and saving after confirmation.
async function importPeople() {
  const setup = await importSetup();
  if (!setup || setup === "no") return;
  const { kind, path, treeId, newTreeName, newTreeFolder } = setup;
  const prev = await call("import_preview", { path, kind, treeId });
  if (!prev.rows.length) { toast(t("imp.noPeople") + (prev.warnings[0] ? " " + prev.warnings[0] : ""), true); return; }
  const dupLabel = t(kind === "gedcom" ? "imp.dupGedcom" : "imp.dupExcel");
  const body = `<div class="btnrow" style="margin-bottom:8px"><button id="allOn">${esc(t("imp.allOn"))}</button><button id="allOff">${esc(t("imp.allOff"))}</button>
      <span class="spacer"></span><span class="hint" id="cnt"></span></div>
    <div class="minitable" style="max-height:340px"><table><thead><tr><th></th><th>${esc(t("imp.colName"))}</th><th>${esc(t("imp.colBorn"))}</th><th>${esc(t("imp.colDied"))}</th><th>${esc(t("imp.colGender"))}</th><th>${esc(t("imp.colOcc"))}</th><th>${esc(t("imp.colPlaces"))}</th><th></th></tr></thead><tbody>
    ${prev.rows.map((r) => `<tr><td><input type="checkbox" data-i="${r.index}" ${r.exists ? "" : "checked"} style="width:auto"></td><td>${esc(r.name)}</td><td>${esc(r.born)}</td><td>${esc(r.died)}</td>
      <td>${esc(r.gender)}</td><td>${esc(r.occupation)}</td><td>${r.places || ""}</td><td class="hint">${r.exists ? esc(dupLabel) : ""}</td></tr>`).join("")}</tbody></table></div>
    <div class="hint">${kind === "gedcom" ? esc(t("imp.families", { n: prev.families })) + " " : ""}${esc(t("imp.encoding", { enc: prev.encoding }))}</div>
    ${prev.warnings.length ? `<details style="margin-top:8px"><summary class="hint">${esc(t("imp.warnings", { n: prev.warnings.length }))}</summary><div class="hint">${prev.warnings.slice(0, 50).map(esc).join("<br>")}</div></details>` : ""}`;
  const picked = (ov) => [...ov.querySelectorAll("[data-i]")].filter((c) => c.checked).map((c) => parseInt(c.dataset.i, 10));
  const res = await openDialog({
    title: t("imp.previewTitle", { n: prev.rows.length }), wide: true, bodyHtml: body,
    onOpen: (ov) => {
      const upd = () => { ov.querySelector("#cnt").textContent = t("imp.selected", { n: picked(ov).length, total: prev.rows.length }); };
      ov.addEventListener("change", upd);
      ov.querySelector("#allOn").onclick = () => { ov.querySelectorAll("[data-i]").forEach((c) => (c.checked = true)); upd(); };
      ov.querySelector("#allOff").onclick = () => { ov.querySelectorAll("[data-i]").forEach((c) => (c.checked = false)); upd(); };
      upd();
    },
    buttons: [{ id: "no", label: t("common.cancel") }, { id: "ok", label: t("imp.importBtn"), cls: "primary",
      collect: (ov) => { const sel = picked(ov); if (!sel.length) { toast(t("imp.needOne"), true); return undefined; } return sel; } }],
  });
  if (!res || res === "no") return;
  const out = await call("import_commit", { path, kind, treeId, newTreeName, newTreeFolder, selected: res });
  const lines = [t("imp.added", { n: out.added })];
  if (out.skipped_existing) lines.push(t("imp.skippedExisting", { n: out.skipped_existing }));
  if (kind === "gedcom") lines.push(t("imp.links", { s: out.spouse_links, c: out.child_links }));
  if (out.warnings.length) lines.push(t("imp.notes", { n: out.warnings.length, list: out.warnings.slice(0, 20).map(esc).join("<br>") }));
  await openDialog({ title: t("imp.done"), bodyHtml: `<p>${lines.join("<br>")}</p>`, buttons: [{ id: "ok", label: t("common.ok"), cls: "primary" }] });
  state.treeId = out.tree_id;
  await loadTrees(out.tree_id);
}
$("btnImportPeople").onclick = importPeople;
