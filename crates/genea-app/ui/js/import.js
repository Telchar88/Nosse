// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Genea - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Importing people from GEDCOM and Excel (preview and save).

// ---------- importing people (GEDCOM / Excel) ----------
$("btnTemplate").onclick = async () => {
  const path = await window.__TAURI__.dialog.save({ title: "Zapisz szablon", defaultPath: "Szablon_import_osob.xlsx", filters: [{ name: "Excel", extensions: ["xlsx"] }] });
  if (!path) return;
  await call("write_excel_template", { path });
  toast("Zapisano szablon Excela.");
};

// Step 1: the source, file, target tree.
async function importSetup() {
  const chosen = { path: "" };
  const folderHtml = await folderFieldHtml("newTreeFolder");
  return openDialog({
    title: "Import osób", bodyHtml: `<div class="field radios"><label style="margin-bottom:6px">Rodzaj pliku</label>
        <label><input type="radio" name="kind" value="gedcom" checked> GEDCOM (.ged)</label>
        <label><input type="radio" name="kind" value="excel"> Excel (.xlsx)</label></div>
      <div class="field" style="margin-top:12px"><label>Plik</label><div class="btnrow"><button id="pickFile">Wybierz plik…</button><span id="fileName" class="hint">nie wybrano</span></div></div>
      <div class="field" style="margin-top:12px"><label>Drzewo docelowe</label>
        <select id="treeSel">${state.trees.map((t) => `<option value="${t.id}">${esc(t.name)}</option>`).join("")}<option value="">— nowe drzewo —</option></select>
        <input id="newTree" placeholder="Nazwa nowego drzewa" style="margin-top:8px;display:none"></div>
      <div id="newTreeFolderBox" style="display:none">${folderHtml}</div>
      <div class="hint" style="margin-top:10px">Przed zapisem zobaczysz podgląd i wybierzesz, które osoby zaimportować.</div>`,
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
        const path = await window.__TAURI__.dialog.open({ title: "Wybierz plik", multiple: false, filters });
        if (path) { chosen.path = path; ov.querySelector("#fileName").textContent = path.split(/[\\/]/).pop(); }
      };
    },
    buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "Podgląd…", cls: "primary",
      collect: (ov) => {
        if (!chosen.path) { toast("Najpierw wybierz plik.", true); return undefined; }
        const treeId = ov.querySelector("#treeSel").value || null, name = ov.querySelector("#newTree").value.trim();
        if (!treeId && !name) { toast("Podaj nazwę nowego drzewa.", true); return undefined; }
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
  if (!prev.rows.length) { toast("W pliku nie znaleziono żadnych osób." + (prev.warnings[0] ? " " + prev.warnings[0] : ""), true); return; }
  const dupLabel = kind === "gedcom" ? "już w drzewie" : "możliwy duplikat";
  const body = `<div class="btnrow" style="margin-bottom:8px"><button id="allOn">Zaznacz wszystkie</button><button id="allOff">Odznacz wszystkie</button>
      <span class="spacer"></span><span class="hint" id="cnt"></span></div>
    <div class="minitable" style="max-height:340px"><table><thead><tr><th></th><th>Nazwisko i imię</th><th>Ur.</th><th>Zm.</th><th>Płeć</th><th>Zawód</th><th>Miejsc</th><th></th></tr></thead><tbody>
    ${prev.rows.map((r) => `<tr><td><input type="checkbox" data-i="${r.index}" ${r.exists ? "" : "checked"} style="width:auto"></td><td>${esc(r.name)}</td><td>${esc(r.born)}</td><td>${esc(r.died)}</td>
      <td>${esc(r.gender)}</td><td>${esc(r.occupation)}</td><td>${r.places || ""}</td><td class="hint">${r.exists ? dupLabel : ""}</td></tr>`).join("")}</tbody></table></div>
    <div class="hint">${kind === "gedcom" ? `Rodzin w pliku: ${prev.families}. Powiązania powstaną tylko między zaznaczonymi osobami. ` : ""}Kodowanie: ${esc(prev.encoding)}.</div>
    ${prev.warnings.length ? `<details style="margin-top:8px"><summary class="hint">Ostrzeżenia (${prev.warnings.length})</summary><div class="hint">${prev.warnings.slice(0, 50).map(esc).join("<br>")}</div></details>` : ""}`;
  const picked = (ov) => [...ov.querySelectorAll("[data-i]")].filter((c) => c.checked).map((c) => parseInt(c.dataset.i, 10));
  const res = await openDialog({
    title: `Podgląd importu (${prev.rows.length} osób)`, wide: true, bodyHtml: body,
    onOpen: (ov) => {
      const upd = () => { ov.querySelector("#cnt").textContent = `Zaznaczone: ${picked(ov).length} z ${prev.rows.length}`; };
      ov.addEventListener("change", upd);
      ov.querySelector("#allOn").onclick = () => { ov.querySelectorAll("[data-i]").forEach((c) => (c.checked = true)); upd(); };
      ov.querySelector("#allOff").onclick = () => { ov.querySelectorAll("[data-i]").forEach((c) => (c.checked = false)); upd(); };
      upd();
    },
    buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "Importuj zaznaczone", cls: "primary",
      collect: (ov) => { const sel = picked(ov); if (!sel.length) { toast("Zaznacz co najmniej jedną osobę.", true); return undefined; } return sel; } }],
  });
  if (!res || res === "no") return;
  const out = await call("import_commit", { path, kind, treeId, newTreeName, newTreeFolder, selected: res });
  const lines = [`Dodano osób: <b>${out.added}</b>`];
  if (out.skipped_existing) lines.push(`Pominięto (już w drzewie): ${out.skipped_existing}`);
  if (kind === "gedcom") lines.push(`Małżeństw: ${out.spouse_links}, powiązań rodzic–dziecko: ${out.child_links}`);
  if (out.warnings.length) lines.push(`<span class="hint">Uwagi (${out.warnings.length}):<br>${out.warnings.slice(0, 20).map(esc).join("<br>")}</span>`);
  await openDialog({ title: "Import zakończony", bodyHtml: `<p>${lines.join("<br>")}</p>`, buttons: [{ id: "ok", label: "OK", cls: "primary" }] });
  state.treeId = out.tree_id;
  await loadTrees(out.tree_id);
}
$("btnImportPeople").onclick = importPeople;
