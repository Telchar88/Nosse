// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Genea - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Trees, .genpak packages, comparing and merging, exchange through a shared folder.

// ---------- trees ----------
async function loadTrees(selectId) {
  state.trees = await call("list_trees");
  const keep = selectId ?? state.treeId ?? state.defaultTreeId;
  state.treeId = state.trees.some((t) => t.id === keep) ? keep : (state.trees[0]?.id ?? null);
  renderTrees();
  await loadPersons();
}
function renderTrees() {
  // The default tree (★) always at the very top of the list; the rest alphabetically (Polish letters).
  state.trees.sort((a, b) => (b.id === state.defaultTreeId) - (a.id === state.defaultTreeId) || a.name.localeCompare(b.name, "pl"));
  $("trees").innerHTML = state.trees.map((t) => `<li data-id="${t.id}" class="${t.id === state.treeId ? "sel" : ""}">${esc(t.name)}${t.id === state.defaultTreeId ? " ★" : ""}</li>`).join("");
  $("btnDelTree").disabled = !state.treeId;
}
$("trees").addEventListener("click", async (e) => {
  const li = e.target.closest("li");
  if (!li || li.dataset.id === state.treeId) return;
  state.treeId = li.dataset.id;
  $("qLast").value = $("qFirst").value = "";
  renderTrees();
  await loadPersons();
});
// A "Folder on disk" field: free text with suggestions of existing folders that no tree uses yet
// (e.g. a tree copied from an earlier version). Empty = a folder named after the tree.
async function folderFieldHtml(id) {
  let free = [];
  try { free = (await call("data_folders")).filter((f) => !f.used_by); } catch { /* suggestions are optional */ }
  const options = free.map((f) => `<option value="${esc(f.name)}">${f.surnames ? esc(`${f.surnames} folderów nazwisk`) : ""}</option>`).join("");
  return `<div class="field" style="margin-top:12px"><label>Folder na dysku (opcjonalnie)</label>
      <input id="${id}" list="${id}List" placeholder="domyślnie: nazwa drzewa" autocomplete="off"><datalist id="${id}List">${options}</datalist>
      <div class="hint">Wpisz nazwę istniejącego folderu, żeby użyć zawartych w nim folderów osób (np. skopiowanych z wcześniejszej wersji). Folder leży w katalogu plików; sama nazwa, bez ścieżki.</div></div>`;
}
$("btnNewTree").onclick = async () => {
  const folderHtml = await folderFieldHtml("newTreeFolder");
  const res = await openDialog({
    title: "Nowe drzewo",
    bodyHtml: `<div class="field"><label>Nazwa drzewa</label><input id="newTreeName" placeholder="np. Drzewo Kowalskich"></div>${folderHtml}`,
    buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "Utwórz", cls: "primary",
      collect: (ov) => {
        const name = ov.querySelector("#newTreeName").value.trim();
        if (!name) { toast("Podaj nazwę drzewa.", true); return undefined; }
        return { name, folder: ov.querySelector("#newTreeFolder").value.trim() || null };
      } }],
    onOpen: (ov) => ov.querySelector("#newTreeName").addEventListener("keydown", (e) => { if (e.key === "Enter") ov.querySelector('[data-id="ok"]').click(); }),
  });
  if (!res || res === "no") return;
  const t = await call("create_tree", { name: res.name, folder: res.folder });
  toast(`Utworzono drzewo „${t.name}”.`);
  await loadTrees(t.id);
};
$("btnDelTree").onclick = async () => {
  const tree = state.trees.find((t) => t.id === state.treeId);
  if (!tree) return;
  const res = await openDialog({
    title: "Usuń drzewo",
    bodyHtml: `<p>Osoby, które należą <b>tylko</b> do drzewa „${esc(tree.name)}”, zostaną usunięte z bazy.
      Osoby współdzielone z innymi drzewami zostaną tylko odpięte. Foldery na dysku nie są kasowane.</p>
      <div class="field"><label>Aby potwierdzić, wpisz nazwę drzewa</label><input id="dlgText"></div>`,
    buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "Usuń drzewo", cls: "primary danger",
      collect: (ov) => ov.querySelector("#dlgText").value.trim() === tree.name ? "ok" : (toast("Nazwa się nie zgadza.", true), undefined) }],
  });
  if (res !== "ok") return;
  const r = await call("delete_tree", { treeId: tree.id });
  toast(`Usunięto drzewo. Osoby usunięte: ${r.removed}, odpięte: ${r.detached}.`);
  state.treeId = null;
  await loadTrees();
};

// ---------- paczki .genpak ----------
const GENPAK_FILTER = [{ name: "Paczka Genea", extensions: ["genpak"] }];
$("btnExport").onclick = async () => {
  const path = await window.__TAURI__.dialog.save({ title: "Zapisz paczkę", defaultPath: "genea.genpak", filters: GENPAK_FILTER });
  if (!path) return;
  const r = await call("export_genpak", { path });
  toast(`Zapisano paczkę: ${r.files} plików, ${r.megabytes.toFixed(1)} MB.`);
  if (r.missing.length) toast(`Brakujące pliki (pominięte): ${r.missing.length}, np. ${r.missing[0]}`, true);
  else if (r.hash_mismatch.length) toast(`Pliki zmienione na dysku od zapisu w bazie: ${r.hash_mismatch.length}, np. ${r.hash_mismatch[0]}`, true);
};
$("btnImport").onclick = async () => {
  const path = await window.__TAURI__.dialog.open({ title: "Wybierz paczkę", multiple: false, filters: GENPAK_FILTER });
  if (!path) return;
  const ok = await askConfirm("Import paczki", "Wczytać paczkę do bazy? Działa tylko, gdy w programie nie ma jeszcze żadnych drzew.", "Importuj");
  if (!ok) return;
  const files = await call("import_genpak", { path });
  toast(`Zaimportowano paczkę (plików: ${files}).`);
  state.treeId = null;
  await loadTrees();
};

// ---------- comparing and merging with a package ----------
const TABLE_NAMES = { trees: "Drzewa", persons: "Osoby", tree_persons: "Osoby w drzewach", relationships: "Powiązania rodzinne", residences: "Miejsca zamieszkania", events: "Zdarzenia", media_files: "Pliki" };
const FIELD_NAMES = { first_name: "Imię", last_name: "Nazwisko", maiden_name: "Nazwisko panieńskie", gender: "Płeć", birth_date: "Data urodzenia", birth_year: "Rok urodzenia",
  birth_place: "Miejsce urodzenia", birth_country: "Kraj urodzenia", birth_voivodeship: "Województwo urodzenia", death_date: "Data śmierci", death_place: "Miejsce śmierci",
  death_country: "Kraj śmierci", death_voivodeship: "Województwo śmierci", death_cemetery: "Cmentarz", notes: "Notatki", name: "Nazwa", folder_path: "Folder", gedcom_id: "Id GEDCOM",
  kind: "Rodzaj", date: "Data", place: "Miejsce", street: "Ulica", house_number: "Nr domu", flat_number: "Nr mieszkania", city: "Miejscowość", region: "Region", country: "Kraj",
  latitude: "Szerokość", longitude: "Długość", date_from: "Od", date_to: "Do", reason: "Powód", file_path: "Ścieżka pliku", description: "Opis", certificate_type: "Akt",
  sha256: "Skrót pliku", size: "Rozmiar", deleted: "Usunięty", person1_id: "Osoba 1", person2_id: "Osoba 2", person_id: "Osoba", tree_id: "Drzewo" };
const fieldName = (f) => FIELD_NAMES[f] ?? f;
const showVal = (v) => (v === null || v === undefined ? "(puste)" : v === "" ? "(puste)" : String(v).length > 80 ? String(v).slice(0, 80) + "…" : String(v));
const KIND_NAMES = { remote_only: "nowe w paczce", remote_changed: "zmienione w paczce", conflict: "KONFLIKT", local_changed: "zmienione u nas", local_only: "tylko u nas" };

function planReport(plan) {
  const L = [`Porównanie z paczką (źródło: ${plan.partner_platform}, utworzona ${plan.pack_created_at})`, ""];
  if (!plan.has_base) L.push("Uwaga: brak zapamiętanego stanu z poprzedniej wymiany, więc każda różnica jest konfliktem.", "");
  L.push("Podsumowanie:");
  for (const c of plan.counts) L.push(`  ${TABLE_NAMES[c.table]}: takie same ${c.same}, nowe w paczce ${c.remote_only}, tylko u nas ${c.local_only}, zmienione w paczce ${c.remote_changed}, zmienione u nas ${c.local_changed}, konflikty ${c.conflicts}` + (c.duplicates ? `, duplikaty ${c.duplicates}` : ""));
  for (const kind of ["conflict", "remote_changed", "remote_only", "local_changed", "local_only"]) {
    const rows = plan.records.filter((r) => r.kind === kind);
    if (!rows.length) continue;
    L.push("", `${KIND_NAMES[kind].toUpperCase()} (${rows.length}):`);
    for (const r of rows) {
      L.push(`  [${TABLE_NAMES[r.table]}] ${r.label}`);
      if (kind !== "remote_only" && kind !== "local_only") for (const f of r.fields) L.push(`      ${fieldName(f.field)}: u nas ${showVal(f.local)} | w paczce ${showVal(f.remote)} (${f.resolution})`);
    }
  }
  return L.join("\n");
}

async function syncWithPack(given) {
  const path = typeof given === "string" ? given
    : await window.__TAURI__.dialog.open({ title: "Wybierz paczkę do porównania", multiple: false, filters: GENPAK_FILTER });
  if (!path) return;
  const plan = await call("sync_plan", { path });
  const incoming = plan.records.filter((r) => r.kind === "remote_only" || r.kind === "remote_changed");
  const conflicts = plan.records.filter((r) => r.kind === "conflict");
  const ours = plan.records.filter((r) => r.kind === "local_changed" || r.kind === "local_only");
  const detail = (r) => r.fields.map((f) => `<div class="hint">${esc(fieldName(f.field))}: ${esc(showVal(f.local))} → <b>${esc(showVal(f.remote))}</b></div>`).join("");
  const summary = `<div class="minitable"><table><thead><tr><th>Dane</th><th>Takie same</th><th>Nowe w paczce</th><th>Tylko u nas</th><th>Zmienione w paczce</th><th>Zmienione u nas</th><th>Konflikty</th></tr></thead><tbody>
    ${plan.counts.map((c) => `<tr><td>${TABLE_NAMES[c.table]}</td><td>${c.same}</td><td>${c.remote_only}</td><td>${c.local_only}</td><td>${c.remote_changed}</td><td>${c.local_changed}</td><td>${c.conflicts ? "<b>" + c.conflicts + "</b>" : 0}</td></tr>`).join("")}</tbody></table></div>`;
  const incomingHtml = incoming.length ? `<h4>Do przyjęcia z paczki (${incoming.length})</h4><div class="minitable" style="max-height:220px"><table><tbody>
    ${incoming.map((r) => `<tr><td style="width:28px"><input type="checkbox" data-take="${esc(r.key)}" checked style="width:auto"></td><td>${esc(TABLE_NAMES[r.table])}</td><td>${esc(r.label)}</td>
      <td class="hint">${KIND_NAMES[r.kind]}${r.kind === "remote_changed" ? "<details><summary>co się zmienia</summary>" + detail(r) + "</details>" : ""}</td></tr>`).join("")}</tbody></table></div>` : "";
  const conflictHtml = conflicts.length ? `<h4>Konflikty (${conflicts.length}): wybierz wartość pole po polu</h4>
    ${conflicts.map((r) => `<div class="minitable" style="padding:8px 10px" data-conflict="${esc(r.key)}"><div><b>${esc(TABLE_NAMES[r.table])}: ${esc(r.label)}</b>
      <label class="hint" style="margin-left:12px"><input type="checkbox" data-skip="${esc(r.key)}" style="width:auto"> pomiń ten rekord</label></div>
      ${r.fields.filter((f) => f.resolution === "conflict").map((f, i) => `<div style="margin-top:6px"><span class="hint">${esc(fieldName(f.field))}</span><div class="radios">
        <label><input type="radio" name="c_${esc(r.key)}_${esc(f.field)}" value="local" ${f.suggested === "local" ? "checked" : ""}> nasza: ${esc(showVal(f.local))}</label>
        <label><input type="radio" name="c_${esc(r.key)}_${esc(f.field)}" value="remote" ${f.suggested === "remote" ? "checked" : ""}> z paczki: ${esc(showVal(f.remote))}</label></div></div>`).join("")}
      ${r.fields.filter((f) => f.resolution !== "conflict").length ? `<div class="hint" style="margin-top:6px">Pozostałe zmiany scalane automatycznie: ${r.fields.filter((f) => f.resolution !== "conflict").map((f) => esc(fieldName(f.field))).join(", ")}</div>` : ""}</div>`).join("")}` : "";
  const oursHtml = ours.length ? `<details style="margin-top:10px"><summary class="hint">Tylko u nas lub zmienione u nas (${ours.length}); paczka ich nie zmienia</summary><div class="hint">${ours.slice(0, 200).map((r) => esc(TABLE_NAMES[r.table] + ": " + r.label)).join("<br>")}${ours.length > 200 ? "<br>…" : ""}</div></details>` : "";
  const body = `<div class="hint" style="margin-bottom:8px">Źródło: ${esc(plan.partner_platform)}, paczka z ${esc(plan.pack_created_at.slice(0, 16).replace("T", " "))}.</div>
    ${plan.has_base ? "" : '<div class="hint" style="color:var(--danger);margin-bottom:8px">To pierwsze porównanie z tą bazą: nie ma zapamiętanego stanu z poprzedniej wymiany, więc każda różnica jest konfliktem do rozstrzygnięcia.</div>'}
    ${summary}${incomingHtml}${conflictHtml}${oursHtml}`;
  const nothing = !incoming.length && !conflicts.length;
  const res = await openDialog({
    title: "Porównanie z paczką", wide: true, bodyHtml: nothing ? body + '<p style="margin-top:12px"><b>Baza nie wymaga scalania z tej paczki.</b></p>' : body,
    buttons: [{ id: "report", label: "Zapisz raport…", action: async () => {
        const out = await window.__TAURI__.dialog.save({ title: "Zapisz raport", defaultPath: "raport_porownania.txt", filters: [{ name: "Tekst", extensions: ["txt"] }] });
        if (out) { await call("save_text_file", { path: out, text: planReport(plan) }); toast("Zapisano raport."); }
        throw new Error("zostań");   // okno zostaje otwarte
      } },
      { id: "no", label: "Zamknij" },
      ...(nothing ? [] : [{ id: "ok", label: "Zastosuj zaznaczone", cls: "primary",
        collect: (ov) => {
          const skip = [], choices = {};
          ov.querySelectorAll("[data-take]").forEach((c) => { if (!c.checked) skip.push(c.dataset.take); });
          for (const r of conflicts) {
            if (ov.querySelector(`[data-skip="${CSS.escape(r.key)}"]`).checked) { skip.push(r.key); continue; }
            for (const f of r.fields.filter((x) => x.resolution === "conflict"))
              choices[`${r.key}:${f.field}`] = ov.querySelector(`[name="c_${CSS.escape(r.key)}_${CSS.escape(f.field)}"]:checked`)?.value ?? "local";
          }
          return { skip, choices };
        } }])],
  });
  if (!res || typeof res !== "object") return;
  const out = await call("sync_apply", { path, decisions: res });
  const lines = [`Dodano rekordów: <b>${out.added}</b>`, `Zaktualizowano: <b>${out.updated}</b>`];
  if (out.skipped) lines.push(`Pominięto: ${out.skipped}`);
  if (out.files_copied) lines.push(`Skopiowano plików: ${out.files_copied}`);
  if (out.folders_created) lines.push(`Utworzono folderów: ${out.folders_created}`);
  if (out.warnings.length) lines.push(`<span class="hint">Uwagi (${out.warnings.length}):<br>${out.warnings.slice(0, 20).map(esc).join("<br>")}</span>`);
  await openDialog({ title: "Scalanie zakończone", bodyHtml: `<p>${lines.join("<br>")}</p>`, buttons: [{ id: "ok", label: "OK", cls: "primary" }] });
  await loadTrees();
}
$("btnSync").onclick = () => syncWithPack();

// ---------- exchange through a shared folder ----------
async function exchangeDialog() {
  let packs = [], dir = await call("get_exchange_dir"), closeFn = null;
  const label = { linux: "Linux", windows: "Windows", macos: "macOS" };
  const render = (ov) => {
    ov.querySelector("#exDir").textContent = dir || "nie wskazano";
    ov.querySelector("#exPublish").disabled = !dir;
    const others = packs.filter((p) => !p.mine), mine = packs.filter((p) => p.mine);
    ov.querySelector("#exList").innerHTML = !dir ? '<div class="empty">Wskaż folder wymiany, żeby zobaczyć paczki.</div>'
      : (others.length ? `<table><thead><tr><th>Z systemu</th><th>Utworzona</th><th>Rozmiar</th><th></th></tr></thead><tbody>${others.map((p) =>
        `<tr><td>${esc(label[p.platform] ?? p.platform)}</td><td>${esc(p.created_at.slice(0, 16).replace("T", " "))}</td><td>${p.megabytes.toFixed(1)} MB</td>
         <td><button data-pack="${esc(p.path)}" class="primary">Porównaj i scal…</button></td></tr>`).join("")}</tbody></table>`
        : '<div class="empty">Brak paczek z innych baz w tym folderze.</div>')
      + (mine.length ? `<div class="hint" style="padding:6px 10px">Twoja ostatnia paczka w folderze: ${esc(mine[0].created_at.slice(0, 16).replace("T", " "))}.</div>` : "");
  };
  const refresh = async (ov) => { packs = dir ? await call("exchange_list").catch(() => []) : []; render(ov); };
  await openDialog({
    title: "Wymiana przez wspólny folder", wide: true,
    bodyHtml: `<div class="field"><label>Folder wymiany</label><div class="btnrow"><b id="exDir"></b><span class="spacer"></span><button id="exPick">Zmień…</button></div>
      <div class="hint">Np. udział sieciowy Windows. Po folderze krążą tylko paczki .genpak; sama baza zostaje na dysku lokalnym.</div></div>
      <div class="btnrow" style="margin:12px 0"><button id="exPublish" class="primary">Wyślij moją wersję do folderu</button><span class="hint">zastępuje Twoją poprzednią paczkę</span></div>
      <div class="field"><label>Paczki z innych baz</label></div><div class="minitable" id="exList" style="max-height:260px"></div>`,
    onOpen: (ov) => {
      closeFn = () => ov.querySelector("[data-id=ok]").click();
      ov.querySelector("#exPick").onclick = async () => {
        const p = await window.__TAURI__.dialog.open({ title: "Folder wymiany", directory: true, multiple: false });
        if (!p) return;
        await call("set_exchange_dir", { path: p }); dir = p; await refresh(ov);
      };
      ov.querySelector("#exPublish").onclick = async () => {
        ov.querySelector("#exPublish").disabled = true;
        try {
          const r = await call("exchange_publish");
          toast(`Wysłano paczkę: ${r.files} plików, ${r.megabytes.toFixed(1)} MB.`);
          if (r.missing.length) toast(`Brakujące pliki (pominięte): ${r.missing.length}`, true);
        } catch { /* komunikat już pokazany */ }
        await refresh(ov);
      };
      ov.querySelector("#exList").addEventListener("click", (e) => {
        const b = e.target.closest("[data-pack]"); if (!b) return;
        ov.dataset.go = b.dataset.pack; closeFn();
      });
      refresh(ov);
    },
    buttons: [{ id: "ok", label: "Zamknij", cls: "primary", collect: (ov) => ov.dataset.go || "done" }],
  }).then(async (res) => { if (res && res !== "done") await syncWithPack(res); });
}
$("btnExchange").onclick = exchangeDialog;
