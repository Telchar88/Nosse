"use strict";
const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

const state = { trees: [], treeId: null, persons: [], selectedId: null, parents: {}, defaultTreeId: null };

// ---------- komunikaty ----------
let toastTimer;
function toast(msg, isErr) {
  const t = $("toast");
  t.textContent = msg;
  t.className = isErr ? "err" : "";
  t.style.display = "block";
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.style.display = "none"), isErr ? 7000 : 3500);
}
async function call(cmd, args) {
  try { return await invoke(cmd, args); }
  catch (e) { toast(String(e), true); throw e; }
}

// ---------- okna dialogowe ----------
const dialogStack = [];
function openDialog({ title, bodyHtml, wide, fixed, xl, cls, buttons, onOpen }) {
  return new Promise((resolve) => {
    const ov = document.createElement("div");
    ov.className = "overlay";
    ov.innerHTML = `<div class="dialog ${wide ? "wide" : ""} ${fixed ? "fixed" : ""} ${xl ? "xl" : ""} ${cls || ""}" role="dialog" aria-modal="true">
      <h3><span>${esc(title)}</span><button type="button" class="x" aria-label="${esc(typeof t === "function" ? t("close") : "Zamknij")}" title="${esc(typeof t === "function" ? t("close") : "Zamknij")}">×</button></h3><div class="body">${bodyHtml}</div><div class="actions"></div></div>`;
    const actions = ov.querySelector(".actions");
    const close = (v) => { document.removeEventListener("keydown", onKey, true); dialogStack.splice(dialogStack.indexOf(ov), 1); ov.remove(); resolve(v); };
    const onKey = (e) => { if (e.key === "Escape" && dialogStack[dialogStack.length - 1] === ov) { e.stopPropagation(); close(null); } };
    dialogStack.push(ov);
    document.addEventListener("keydown", onKey, true);
    ov.querySelector(".x").onclick = () => close(null);   // krzyżyk = to samo co Esc
    for (const b of buttons) {
      const el = document.createElement("button");
      el.textContent = b.label;
      if (b.cls) el.className = b.cls;
      el.dataset.id = b.id;
      el.onclick = async () => {
        const v = b.collect ? b.collect(ov) : b.id;
        if (v === undefined) return;       // walidacja nie przeszła
        if (b.action) { try { await b.action(v, ov); } catch { return; } }
        close(v);
      };
      actions.appendChild(el);
    }
    document.body.appendChild(ov);
    onOpen && onOpen(ov);
    const first = ov.querySelector("input, select, textarea");
    if (first) first.focus();
  });
}
const askText = (title, label, placeholder = "") => openDialog({
  title, bodyHtml: `<div class="field"><label>${esc(label)}</label><input id="dlgText" placeholder="${esc(placeholder)}"></div>`,
  buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "OK", cls: "primary", collect: (ov) => { const v = ov.querySelector("#dlgText").value.trim(); return v || undefined; } }],
  onOpen: (ov) => ov.querySelector("#dlgText").addEventListener("keydown", (e) => { if (e.key === "Enter") ov.querySelector('[data-id="ok"]').click(); }),
});
const askConfirm = (title, text, okLabel = "Tak", danger = false) => openDialog({
  title, bodyHtml: `<p>${text}</p>`,
  buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: okLabel, cls: danger ? "primary danger" : "primary" }],
}).then((v) => v === "ok");

// Zaznacza wiersz bez przebudowy tabeli (przebudowa między kliknięciami psuje dwuklik).
const markRow = (tbody, id) => tbody.querySelectorAll("tr").forEach((r) => r.classList.toggle("sel", r.dataset.id === id));
const askChoice = (title, text, buttons) => openDialog({ title, bodyHtml: `<p>${text}</p>`, buttons });

// ---------- dopasowanie nazwisk (miękkie polskie litery) ----------
const baseChar = (c) => c.toLowerCase().replace("ł", "l").normalize("NFD").replace(/[̀-ͯ]/g, "");
function matchesPrefix(text, prefix) {
  if (!prefix) return true;
  const t = Array.from(text.toLowerCase()), p = Array.from(prefix.toLowerCase());
  if (t.length < p.length) return false;
  return p.every((pc, i) => (baseChar(pc) === pc ? baseChar(t[i]) === pc : t[i] === pc));
}
const yearOf = (s) => { const m = /(?<!\d)(1\d{3}|2[01]\d{2})(?!\d)/.exec(s || ""); return m ? m[1] : ""; };
const genderLabel = { get Male() { return t("gender.Male"); }, get Female() { return t("gender.Female"); }, get Unknown() { return ""; } };

// ---------- drzewa ----------
async function loadTrees(selectId) {
  state.trees = await call("list_trees");
  const keep = selectId ?? state.treeId ?? state.defaultTreeId;
  state.treeId = state.trees.some((t) => t.id === keep) ? keep : (state.trees[0]?.id ?? null);
  renderTrees();
  await loadPersons();
}
function renderTrees() {
  // Drzewo domyślne (★) zawsze na samej górze listy; reszta alfabetycznie (polskie litery).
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
$("btnNewTree").onclick = async () => {
  const name = await askText("Nowe drzewo", "Nazwa drzewa", "np. Drzewo Kowalskich");
  if (!name) return;
  const t = await call("create_tree", { name });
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

// ---------- porównywanie i scalanie z paczką ----------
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

// ---------- wymiana przez wspólny folder ----------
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

// ---------- import osób (GEDCOM / Excel) ----------
$("btnTemplate").onclick = async () => {
  const path = await window.__TAURI__.dialog.save({ title: "Zapisz szablon", defaultPath: "Szablon_import_osob.xlsx", filters: [{ name: "Excel", extensions: ["xlsx"] }] });
  if (!path) return;
  await call("write_excel_template", { path });
  toast("Zapisano szablon Excela.");
};

// Krok 1: źródło, plik, drzewo docelowe.
function importSetup() {
  const chosen = { path: "" };
  return openDialog({
    title: "Import osób", bodyHtml: `<div class="field radios"><label style="margin-bottom:6px">Rodzaj pliku</label>
        <label><input type="radio" name="kind" value="gedcom" checked> GEDCOM (.ged)</label>
        <label><input type="radio" name="kind" value="excel"> Excel (.xlsx)</label></div>
      <div class="field" style="margin-top:12px"><label>Plik</label><div class="btnrow"><button id="pickFile">Wybierz plik…</button><span id="fileName" class="hint">nie wybrano</span></div></div>
      <div class="field" style="margin-top:12px"><label>Drzewo docelowe</label>
        <select id="treeSel">${state.trees.map((t) => `<option value="${t.id}">${esc(t.name)}</option>`).join("")}<option value="">— nowe drzewo —</option></select>
        <input id="newTree" placeholder="Nazwa nowego drzewa" style="margin-top:8px;display:none"></div>
      <div class="hint" style="margin-top:10px">Przed zapisem zobaczysz podgląd i wybierzesz, które osoby zaimportować.</div>`,
    onOpen: (ov) => {
      const treeSel = ov.querySelector("#treeSel"), nt = ov.querySelector("#newTree");
      if (state.treeId) treeSel.value = state.treeId;
      const sync = () => { nt.style.display = treeSel.value === "" ? "block" : "none"; };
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
        return { kind: ov.querySelector("[name=kind]:checked").value, path: chosen.path, treeId, newTreeName: treeId ? null : name };
      } }],
  });
}

// Krok 2: podgląd z wyborem osób i zapis po potwierdzeniu.
async function importPeople() {
  const setup = await importSetup();
  if (!setup || setup === "no") return;
  const { kind, path, treeId, newTreeName } = setup;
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
  const out = await call("import_commit", { path, kind, treeId, newTreeName, selected: res });
  const lines = [`Dodano osób: <b>${out.added}</b>`];
  if (out.skipped_existing) lines.push(`Pominięto (już w drzewie): ${out.skipped_existing}`);
  if (kind === "gedcom") lines.push(`Małżeństw: ${out.spouse_links}, powiązań rodzic–dziecko: ${out.child_links}`);
  if (out.warnings.length) lines.push(`<span class="hint">Uwagi (${out.warnings.length}):<br>${out.warnings.slice(0, 20).map(esc).join("<br>")}</span>`);
  await openDialog({ title: "Import zakończony", bodyHtml: `<p>${lines.join("<br>")}</p>`, buttons: [{ id: "ok", label: "OK", cls: "primary" }] });
  state.treeId = out.tree_id;
  await loadTrees(out.tree_id);
}
$("btnImportPeople").onclick = importPeople;

// ---------- osoby ----------
async function loadPersons() {
  state.persons = state.treeId ? await call("list_persons", { treeId: state.treeId }) : [];
  // Imiona rodziców liczone raz na wczytanie drzewa (filtr listy nie odpytuje bazy).
  state.parents = {};
  if (state.treeId) { try { for (const p of await invoke("parent_names", { treeId: state.treeId })) state.parents[p.person_id] = p; } catch { /* kolumny zostaną puste */ } }
  if (!state.persons.some((p) => p.id === state.selectedId)) state.selectedId = null;
  const on = !!state.treeId;
  for (const id of ["qLast", "qFirst", "btnAdd"]) $(id).disabled = !on;
  $("treeTitle").textContent = state.trees.find((x) => x.id === state.treeId)?.name ?? t("tree.choose");
  renderPersons();
  if (typeof updateTiles === "function") updateTiles();
  // Raz na uruchomienie dla danego drzewa: czy w folderach osób są pliki bez rekordu w bazie (np. dopisane przez Genea Foto)?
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
$("persons").addEventListener("contextmenu", (e) => {
  const tr = e.target.closest("tr"); if (!tr) return;
  e.preventDefault();
  state.selectedId = tr.dataset.id; markRow($("persons"), state.selectedId); $("btnEdit").disabled = $("btnDel").disabled = false;
  const items = [["edit", "Edytuj"], ["del", "Usuń osobę"], ["research", t("m.research")], ["review", t("m.addReview")], null, ...Object.entries(RELATIONS).map(([k, v]) => [k, "Dodaj: " + v.label.toLowerCase()])];
  ctx.innerHTML = items.map((i) => (i ? `<button data-act="${i[0]}">${i[1]}</button>` : "<hr>")).join("");
  ctx.style.display = "block";
  ctx.style.left = Math.min(e.clientX, window.innerWidth - ctx.offsetWidth - 6) + "px";
  ctx.style.top = Math.min(e.clientY, window.innerHeight - ctx.offsetHeight - 6) + "px";
});
ctx.addEventListener("click", async (e) => {
  const act = e.target.closest("button")?.dataset.act; if (!act) return;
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
  const ok = await askConfirm("Usuń osobę",
    `Usunąć osobę <b>${esc(p.last_name)} ${esc(p.first_name)}</b> z tego drzewa? Jeśli należy też do innych drzew, zostanie tylko odpięta. Pliki na dysku nie są kasowane.`,
    "Usuń", true);
  if (!ok) return;
  const deleted = await call("remove_person", { treeId: state.treeId, personId: p.id });
  toast(deleted ? "Osoba usunięta." : "Osoba odpięta od drzewa (należy też do innych drzew).");
  await loadPersons();
};

// ---------- formularz osoby ----------
// Pola zakładki "Dane podstawowe". Rodzaje: gender, date (DateEntry), year, addr (ulica|nr domu|nr mieszkania w jednym wierszu),
// country / voiv (pole tekstowe z podpowiedziami: dowolny wpis zostaje, nic nie jest wymuszane), full, notes. Etykiety = klucze i18n.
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
const COUNTRIES = ["Polska", "Ukraina", "Białoruś", "Litwa", "Łotwa", "Niemcy", "Austria", "Czechy", "Słowacja", "Węgry", "Rosja", "Rumunia", "Mołdawia", "Francja", "Wielka Brytania", "USA", "Inny"];
const VOIVODESHIPS = ["dolnośląskie", "kujawsko-pomorskie", "lubelskie", "lubuskie", "łódzkie", "małopolskie", "mazowieckie", "opolskie", "podkarpackie", "podlaskie", "pomorskie", "śląskie",
  "świętokrzyskie", "warmińsko-mazurskie", "wielkopolskie", "zachodniopomorskie", "lwowskie", "stanisławowskie", "tarnopolskie", "wołyńskie", "poleskie", "nowogródzkie", "wileńskie"];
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
const REASONS = { Unknown: "Nieznany", Birth: "Urodzenie", Marriage: "Małżeństwo", Work: "Praca", War: "Wojna", Education: "Nauka", Family: "Rodzina", Other: "Inne" };
const formatAddress = (r) => [[r.street, r.house_number].filter(Boolean).join(" "), r.flat_number && `m. ${r.flat_number}`].filter(Boolean).join(" ");
const hasCoords = (r) => r.latitude != null && r.longitude != null;

function residencesPane(ov, personId) {
  const pane = ov.querySelector('[data-pane="places"]');
  pane.innerHTML = `<div class="minitable"><table><thead><tr><th>Miejscowość</th><th>Adres</th><th>Kraj</th><th>Od</th><th>Do</th><th>Powód</th><th>Mapa</th></tr></thead>
    <tbody></tbody></table><div class="empty" style="display:none;padding:18px">Brak miejsc zamieszkania.</div></div>
    <div class="btnrow"><button data-a="add" class="primary">Dodaj</button><button data-a="edit">Edytuj</button><button data-a="del" class="danger">Usuń</button>
    <span class="spacer"></span><button data-a="map">Mapa migracji</button></div>`;
  const body = pane.querySelector("tbody"), empty = pane.querySelector(".empty");
  let list = [], sel = null;
  const draw = () => {
    body.innerHTML = list.map((r) => `<tr data-id="${r.id}" class="${r.id === sel ? "sel" : ""}"><td>${esc(r.city)}</td><td>${esc(formatAddress(r))}</td><td>${esc(r.country)}</td>
      <td>${esc(r.date_from)}</td><td>${esc(r.date_to)}</td><td>${esc(REASONS[r.reason] ?? r.reason)}</td><td>${hasCoords(r) ? '<span class="ok">✓</span>' : ""}</td></tr>`).join("");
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
    if (!(await askConfirm("Usuń miejsce", `Usunąć miejsce zamieszkania <b>${esc(r.city || formatAddress(r))}</b>?`, "Usuń", true))) return;
    await call("delete_residence", { id: r.id }); load();
  };
  pane.querySelector("[data-a=map]").onclick = () => migrationMap(list);
  return load();
}

async function residenceDialog(personId, existing) {
  const base = existing ?? { id: crypto.randomUUID(), person_id: personId, street: "", house_number: "", flat_number: "", city: "", region: "", country: "",
    latitude: null, longitude: null, date_from: "", date_to: "", reason: "Unknown", reason_details: "", notes: "", source_id: null };
  // Pole źródła (z facts.js); nazwę źródła pobieramy tylko, gdy miejsce je ma.
  let srcName = "";
  if (base.source_id) { try { srcName = ((await invoke("list_sources")).find((x) => x.id === base.source_id) || {}).name || ""; } catch { /* sama nazwa się nie pokaże */ } }
  const src = sourceField(base.source_id, srcName, personId);
  const f = (k, label, cls = "") => `<div class="${cls}"><label>${label}</label><input data-k="${k}"></div>`;
  const body = `<div class="grid">
      ${f("city", "Miejscowość")}${f("country", "Kraj")}
      ${f("street", "Ulica")}${f("region", "Województwo / region")}
      ${f("house_number", "Numer domu")}${f("flat_number", "Numer mieszkania")}
      <div><label>${esc(t("res.from"))}</label><input type="hidden" data-k="date_from"><div class="dateentry" data-date="date_from"></div></div>
      <div><label>${esc(t("res.to"))}</label><input type="hidden" data-k="date_to"><div class="dateentry" data-date="date_to"></div></div>
      <div><label>Powód przeprowadzki</label><select data-k="reason">${Object.entries(REASONS).map(([k, v]) => `<option value="${k}">${v}</option>`).join("")}</select></div>
      <div><label>${esc(t("res.details"))}</label><input data-k="reason_details"></div>
      <div class="full"><label>${esc(t("res.notes"))}</label><textarea data-k="notes" style="min-height:60px"></textarea></div>
      <div class="full" id="resSrc"></div>
      <div class="section">Położenie na mapie</div>
      <div><label>Szerokość geograficzna</label><input data-k="latitude" inputmode="decimal" placeholder="np. 50.0619"></div>
      <div><label>Długość geograficzna</label><input data-k="longitude" inputmode="decimal" placeholder="np. 19.9369"></div>
      <div class="full btnrow"><button id="geoBtn">Znajdź współrzędne (OpenStreetMap)</button><span class="hint" id="geoMsg"></span></div>
      <div class="full" id="geoPick" style="display:none"><label>Znalezione miejsca</label><select id="geoSel"></select></div></div>`;
  let hits = [];
  const res = await openDialog({
    title: existing ? "Edycja miejsca zamieszkania" : "Nowe miejsce zamieszkania", bodyHtml: body,
    onOpen: (ov) => {
      for (const el of ov.querySelectorAll("[data-k]")) el.value = base[el.dataset.k] ?? "";
      ov.querySelectorAll("[data-date]").forEach((box) => DateEntry.attach(box, ov.querySelector(`[data-k="${box.dataset.date}"]`)));
      ov.querySelector("#resSrc").appendChild(src.el);
      const val = (k) => ov.querySelector(`[data-k=${k}]`).value;
      const setCoords = (h) => { ov.querySelector('[data-k=latitude]').value = h.lat; ov.querySelector('[data-k=longitude]').value = h.lon; };
      ov.querySelector("#geoSel").onchange = (e) => setCoords(hits[e.target.value]);
      ov.querySelector("#geoBtn").onclick = async () => {
        const msg = ov.querySelector("#geoMsg"); msg.textContent = "Szukam…";
        try {
          hits = await invoke("geocode_address", { street: val("street"), houseNumber: val("house_number"), city: val("city"), region: val("region"), country: val("country") });
        } catch (e) { msg.textContent = ""; toast(String(e), true); return; }
        if (!hits.length) { msg.textContent = "Nic nie znaleziono. Uprość adres (np. samą miejscowość)."; ov.querySelector("#geoPick").style.display = "none"; return; }
        msg.textContent = hits.length === 1 ? "Znaleziono." : `Znaleziono: ${hits.length}. Wybierz właściwe z listy.`;
        ov.querySelector("#geoSel").innerHTML = hits.map((h, i) => `<option value="${i}">${esc(h.display_name)}</option>`).join("");
        ov.querySelector("#geoPick").style.display = hits.length > 1 ? "block" : "none";
        setCoords(hits[0]);
      };
    },
    buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "Zapisz", cls: "primary",
      collect: (ov) => {
        const r = { ...base };
        for (const el of ov.querySelectorAll("[data-k]")) r[el.dataset.k] = el.value.trim();
        for (const k of ["latitude", "longitude"]) {
          const t = String(r[k]).replace(",", ".");
          r[k] = t === "" ? null : Number(t);
          if (r[k] !== null && !Number.isFinite(r[k])) { toast("Współrzędne muszą być liczbami (np. 50.0619).", true); return undefined; }
        }
        if ((r.latitude === null) !== (r.longitude === null)) { toast("Podaj obie współrzędne albo żadnej.", true); return undefined; }
        r.source_id = src.get();
        return r;
      },
      action: (r) => call("save_residence", { residence: r }) }],
  });
  return res && res !== "no";
}

// ---------- mapa migracji ----------
function migrationMap(residences) {
  const pts = residences.filter(hasCoords)
    .map((r, i) => ({ r, i, y: parseInt(yearOf(r.date_from), 10) || Infinity }))
    .sort((a, b) => a.y - b.y || a.i - b.i).map((x) => x.r);
  if (!pts.length) { toast("Żadne miejsce nie ma współrzędnych. W oknie miejsca użyj „Znajdź współrzędne”.", true); return; }
  const skipped = residences.length - pts.length;
  openDialog({
    title: "Mapa migracji", wide: true,
    bodyHtml: `<div id="map" class="map"></div><div class="hint">Numery pokazują kolejność wg daty „Od”. © autorzy OpenStreetMap${skipped ? `. Pominięto miejsc bez współrzędnych: ${skipped}.` : ""}</div>`,
    buttons: [{ id: "ok", label: "Zamknij", cls: "primary" }],
    onOpen: (ov) => setTimeout(() => {
      const map = L.map(ov.querySelector("#map"), { worldCopyJump: false, minZoom: 2 });
      const Tiles = L.TileLayer.extend({
        createTile(c, done) {
          const img = document.createElement("img");
          const max = 2 ** c.z;
          if (c.y < 0 || c.y >= max) { done(null, img); return img; }
          invoke("map_tile", { z: c.z, x: ((c.x % max) + max) % max, y: c.y }).then((u) => { img.src = u; done(null, img); }, (e) => done(e, img));
          return img;
        },
      });
      new Tiles("", { maxZoom: 18, attribution: "© OpenStreetMap" }).addTo(map);
      const ll = pts.map((r) => [r.latitude, r.longitude]);
      pts.forEach((r, i) => {
        L.marker(ll[i], { icon: L.divIcon({ className: "", html: `<div class="pin">${i + 1}</div>`, iconSize: [26, 26], iconAnchor: [13, 13] }) })
          .bindPopup(`<b>${esc(r.city || formatAddress(r))}</b><br>${esc([r.date_from, r.date_to].filter(Boolean).join(" – "))}<br>${esc(REASONS[r.reason] ?? "")}`).addTo(map);
      });
      if (ll.length > 1) L.polyline(ll, { color: "#2f6b45", weight: 3, opacity: 0.8, dashArray: "6 6" }).addTo(map);
      map.fitBounds(L.latLngBounds(ll).pad(0.3), { maxZoom: 12 });
    }, 50),
  });
}

// ---------- pliki osoby ----------
const CERTS = { None: "", BirthCertificate: "Akt urodzenia", MarriageCertificate: "Akt małżeństwa", DeathCertificate: "Akt zgonu" };
const KINDS = { Photo: "Zdjęcie", Document: "Dokument", Other: "Inne" };
const fmtSize = (n) => (n >= 1048576 ? (n / 1048576).toFixed(1) + " MB" : Math.max(1, Math.round(n / 1024)) + " KB");

function tagDialog(title, init) {
  return openDialog({
    title, bodyHtml: `<div class="grid">
      <div class="full"><label>Plik</label><div><b>${esc(init.file_name)}</b></div></div>
      <div><label>Rodzaj</label><select data-k="kind">${Object.entries(KINDS).map(([k, v]) => `<option value="${k}">${v}</option>`).join("")}</select></div>
      <div><label>Data (wolny tekst)</label><input data-k="date" placeholder="np. 1932"></div>
      <div class="full"><label>Opis</label><input data-k="description" placeholder="np. Akt chrztu Józefa"></div>
      <div class="full" id="certRow"><label>Akt (potwierdza datę urodzenia, ślubu lub zgonu)</label><select data-k="certificate_type">${Object.entries(CERTS).map(([k, v]) => `<option value="${k}">${v || "to nie jest akt"}</option>`).join("")}</select></div></div>`,
    onOpen: (ov) => {
      for (const el of ov.querySelectorAll("[data-k]")) el.value = init[el.dataset.k] ?? "";
      const sync = () => { ov.querySelector("#certRow").style.display = ov.querySelector("[data-k=kind]").value === "Document" ? "block" : "none"; };
      ov.querySelector("[data-k=kind]").onchange = sync; sync();
    },
    buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "OK", cls: "primary",
      collect: (ov) => {
        const r = {};
        for (const el of ov.querySelectorAll("[data-k]")) r[el.dataset.k] = el.value.trim();
        if (r.kind !== "Document") r.certificate_type = "None";
        return r;
      } }],
  });
}

function mediaPane(ov, personId) {
  const pane = ov.querySelector('[data-pane="files"]');
  pane.innerHTML = `<div class="media"><div><div class="minitable fixedrows"><table><colgroup><col style="width:13%"><col style="width:33%"><col style="width:14%"><col style="width:16%"><col style="width:24%"></colgroup><thead><tr><th>Rodzaj</th><th>Opis</th><th>Data</th><th>Akt</th><th>Plik</th></tr></thead><tbody></tbody></table>
    <div class="empty" style="display:none;padding:18px">Brak plików.</div></div>
    <div class="btnrow"><button data-a="add" class="primary">Dodaj plik…</button><button data-a="view">${esc(t("view.button"))}</button><button data-a="edit">Opis…</button><button data-a="open">Otwórz</button><button data-a="del" class="danger">Usuń z listy</button></div>
    <div class="hint" style="margin-top:6px">Plik jest kopiowany do folderu osoby w każdym drzewie, do którego należy. „Usuń z listy” nie kasuje pliku z dysku.</div></div>
    <div class="preview" id="prev">Zaznacz plik, aby zobaczyć podgląd.</div></div>`;
  const body = pane.querySelector("tbody"), empty = pane.querySelector(".empty"), prev = pane.querySelector("#prev");
  let list = [], sel = null, prevBlob = null;
  const fileName = (m) => m.file_path.split("/").pop();
  const draw = () => {
    body.innerHTML = list.map((m) => `<tr data-id="${m.id}" class="${m.id === sel ? "sel" : ""}"><td>${KINDS[m.kind] ?? m.kind}</td><td title="${esc(m.description)}">${esc(m.description)}</td><td title="${esc(m.date)}">${esc(m.date)}</td>
      <td>${esc(CERTS[m.certificate_type] ?? "")}</td><td title="${esc(m.file_path)}">${esc(fileName(m))} <span class="hint">${fmtSize(m.size)}</span></td></tr>`).join("");
    empty.style.display = list.length ? "none" : "block";
    btns();
  };
  const btns = () => { for (const a of ["edit", "open", "del"]) pane.querySelector(`[data-a=${a}]`).disabled = !sel; pane.querySelector("[data-a=view]").disabled = !sel || !previewable(current()); };
  const current = () => list.find((m) => m.id === sel);
  const showPreview = async () => {
    const m = current();
    if (!m) { prev.textContent = "Zaznacz plik, aby zobaczyć podgląd."; return; }
    prev.textContent = "Wczytuję…";
    try {
      const url = await invoke("media_preview", { id: m.id });
      if (current()?.id !== m.id) return;
      if (prevBlob) { URL.revokeObjectURL(prevBlob); prevBlob = null; }
      prev.classList.toggle("clickable", !!url && !url.startsWith("data:application/pdf"));
      if (url && url.startsWith("data:application/pdf")) {
        // PDF od razu w polu podglądu (wbudowana przeglądarka PDF); adres blob: działa tam, gdzie data: bywa blokowane.
        prevBlob = URL.createObjectURL(await (await fetch(url)).blob());
        if (current()?.id !== m.id) { URL.revokeObjectURL(prevBlob); prevBlob = null; return; }
        prev.innerHTML = `<iframe src="${prevBlob}#toolbar=0&navpanes=0"></iframe>`;
      }
      else if (url) { prev.innerHTML = `<img alt="">`; prev.querySelector("img").src = url; }
      else prev.textContent = "Brak podglądu tego rodzaju pliku. Kliknij „Otwórz”.";
    } catch (e) { prev.textContent = String(e); }
  };
  const load = async () => { list = await call("list_media", { personId }); if (!list.some((m) => m.id === sel)) sel = null; draw(); showPreview(); };
  const openSel = async () => { if (sel) await call("open_media", { id: sel }); };
  const viewSel = async () => { const m = current(); if (m) await viewMedia(m.id, fileName(m)); };
  pane.querySelector("[data-a=view]").onclick = viewSel;
  prev.addEventListener("click", () => { if (prev.classList.contains("clickable")) viewSel(); });
  body.addEventListener("click", (e) => { const tr = e.target.closest("tr"); if (tr) { sel = tr.dataset.id; markRow(body, sel); btns(); showPreview(); } });
  body.addEventListener("dblclick", (e) => { if (e.target.closest("tr")) openSel(); });
  // Prawy klik: szybkie oznaczenie rodzaju aktu (akt poświadcza datę), usunięcie oznaczenia, otwarcie pliku.
  body.addEventListener("contextmenu", (e) => {
    const tr = e.target.closest("tr"); if (!tr) return;
    e.preventDefault();
    sel = tr.dataset.id; markRow(body, sel); btns(); showPreview();
    const items = [["BirthCertificate", "m.certBirth"], ["MarriageCertificate", "m.certMarriage"], ["DeathCertificate", "m.certDeath"], ["None", "m.certClear"], null, ["open", "m.openFile"]];
    const menu = document.createElement("div");
    menu.className = "ctx"; menu.style.display = "block";
    menu.innerHTML = items.map((i) => (i ? `<button data-c="${i[0]}">${esc(t(i[1]))}</button>` : "<hr>")).join("");
    document.body.appendChild(menu);
    menu.style.left = Math.min(e.clientX, window.innerWidth - menu.offsetWidth - 6) + "px";
    menu.style.top = Math.min(e.clientY, window.innerHeight - menu.offsetHeight - 6) + "px";
    const off = () => { menu.remove(); document.removeEventListener("click", off, true); };
    menu.addEventListener("click", async (ev) => {
      const b = ev.target.closest("button"); if (!b) return;
      const m = current(); if (!m) return;
      if (b.dataset.c === "open") { await openSel(); return; }
      await call("update_media", { id: m.id, kind: m.kind, description: m.description, date: m.date, certificateType: b.dataset.c });
      await load(); refreshBadges(ov, personId);
    });
    setTimeout(() => document.addEventListener("click", off, true), 0);
  });
  pane.querySelector("[data-a=open]").onclick = openSel;
  pane.querySelector("[data-a=add]").onclick = async () => {
    const path = await window.__TAURI__.dialog.open({ title: "Wybierz plik", multiple: false });
    if (!path) return;
    const sug = await call("suggest_file", { path });
    const t = await tagDialog("Dodaj plik", { file_name: sug.file_name, kind: sug.kind, description: "", date: "", certificate_type: "None" });
    if (!t || t === "no") return;
    const m = await call("add_media", { treeId: state.treeId, personId, srcPath: path, kind: t.kind, description: t.description, date: t.date, certificateType: t.certificate_type });
    sel = m.id; toast("Dodano plik."); await load();
  };
  pane.querySelector("[data-a=edit]").onclick = async () => {
    const m = current(); if (!m) return;
    const t = await tagDialog("Opis pliku", { file_name: fileName(m), kind: m.kind, description: m.description, date: m.date, certificate_type: m.certificate_type });
    if (!t || t === "no") return;
    await call("update_media", { id: m.id, kind: t.kind, description: t.description, date: t.date, certificateType: t.certificate_type }); load(); refreshBadges(ov, personId);
  };
  pane.querySelector("[data-a=del]").onclick = async () => {
    const m = current(); if (!m) return;
    if (!(await askConfirm("Usuń z listy", `Usunąć <b>${esc(fileName(m))}</b> z listy plików osoby? Sam plik zostaje na dysku.`, "Usuń", true))) return;
    await call("delete_media", { id: m.id }); load();
  };
  return load();
}

// Podgląd pliku w dużym oknie: PDF w wbudowanej przeglądarce okna (WebView2/Edge), obraz do przewijania.
const previewable = (m) => !!m && /\.(pdf|jpe?g|png|gif|bmp|webp)$/i.test(m.file_path);
async function viewMedia(id, name) {
  const url = await call("media_preview", { id });
  if (!url) { toast(t("view.tooBig"), true); return; }
  let href = null;
  let body;
  if (url.startsWith("data:application/pdf")) {
    href = URL.createObjectURL(await (await fetch(url)).blob()); // blob: działa w iframe tam, gdzie data: bywa blokowane
    body = `<iframe class="viewer" src="${href}"></iframe>`;
  } else body = `<div class="viewer-img"><img alt="" src="${url}"></div>`;
  await openDialog({ title: name, xl: true, bodyHtml: body, buttons: [{ id: "no", label: t("close") }, { id: "open", label: t("view.external"), action: () => call("open_media", { id }) }] });
  if (href) URL.revokeObjectURL(href);
}

// ---------- formularz osoby ----------
// ---------- rodzina ----------
const RELATIONS = {
  father: { label: "Ojciec", gender: "Male" }, mother: { label: "Matka", gender: "Female" },
  husband: { label: "Mąż", gender: "Male" }, wife: { label: "Żona", gender: "Female" },
  son: { label: "Syn", gender: "Male" }, daughter: { label: "Córka", gender: "Female" },
};
function roleLabel(m) {
  const g = m.person.gender;
  if (m.role === "parent") return g === "Male" ? "Ojciec" : g === "Female" ? "Matka" : "Rodzic";
  if (m.role === "spouse") return g === "Male" ? "Mąż" : g === "Female" ? "Żona" : "Małżonek";
  return g === "Male" ? "Syn" : g === "Female" ? "Córka" : "Dziecko";
}
const lifeYears = (p) => { const b = p.birth_year ?? yearOf(p.birth_date), d = yearOf(p.death_date); return b || d ? `${b || "?"}–${d}` : ""; };

// Okno wyboru: kim jest krewny, nowa czy istniejąca osoba, drugi rodzic dziecka.
function relativeDialog(person, fam, preset) {
  const spouses = fam.filter((m) => m.role === "spouse");
  const body = `${preset ? "" : `<div class="field"><label>Kim jest dodawana osoba dla: ${esc(person.last_name)} ${esc(person.first_name)}</label>
      <select id="relSel">${Object.entries(RELATIONS).map(([k, v]) => `<option value="${k}">${v.label}</option>`).join("")}</select></div>`}
    <div class="field radios" style="margin-top:12px"><label style="margin-bottom:6px">Osoba</label>
      <label><input type="radio" name="mode" value="new" checked> Nowa osoba</label>
      <label><input type="radio" name="mode" value="existing"> Istniejąca osoba z drzewa</label></div>
    <div class="field" id="otherRow" style="margin-top:12px;display:none"><label>Drugi rodzic dziecka</label>
      <select id="otherSel"><option value="">(drugi rodzic nieznany)</option>${spouses.map((m) => `<option value="${m.person.id}">${esc(m.person.last_name)} ${esc(m.person.first_name)}</option>`).join("")}</select></div>`;
  return openDialog({
    title: preset ? `Dodaj: ${RELATIONS[preset].label.toLowerCase()}` : "Dodaj krewnego", bodyHtml: body,
    onOpen: (ov) => {
      const sync = () => {
        const rel = preset ?? ov.querySelector("#relSel").value;
        const isChild = rel === "son" || rel === "daughter";
        ov.querySelector("#otherRow").style.display = isChild ? "block" : "none";
        if (isChild && spouses.length === 1) ov.querySelector("#otherSel").value = spouses[0].person.id;
      };
      ov.querySelector("#relSel")?.addEventListener("change", sync); sync();
    },
    buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "Dalej", cls: "primary",
      collect: (ov) => ({ relation: preset ?? ov.querySelector("#relSel").value, mode: ov.querySelector("[name=mode]:checked").value,
        other: ov.querySelector("#otherSel").value || null }) }],
  });
}

// Wybór istniejącej osoby z bieżącego drzewa (z wyszukiwarką).
async function pickPerson(excludeIds) {
  const pool = state.persons.filter((p) => !excludeIds.has(p.id));
  if (!pool.length) { toast("W tym drzewie nie ma innych osób do wyboru.", true); return null; }
  const res = await openDialog({
    title: "Wybierz osobę", bodyHtml: `<div class="field"><label>Szukaj (początek nazwiska lub imienia)</label><input id="pickQ"></div>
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
    buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "Wybierz", cls: "primary",
      collect: (ov) => ov.querySelector("#pickList").value || undefined }],
  });
  return res && res !== "no" ? res : null;
}

const prefillFor = (person, relation) => {
  const pre = { gender: RELATIONS[relation].gender };
  // nazwisko ojca przechodzi na dzieci; żona zwykle nosi nazwisko męża
  if ((relation === "father") || ((relation === "son" || relation === "daughter") && person.gender === "Male")
      || (relation === "husband" && person.gender === "Female")) pre.last_name = person.last_name;
  return pre;
};

// Dodaje krewnego (z menu kontekstowego lub zakładki Rodzina). Zwraca true, gdy coś dodano.
async function addRelativeFlow(person, preset) {
  const fam = await call("get_family", { personId: person.id });
  const choice = await relativeDialog(person, fam, preset);
  if (!choice || choice === "no") return false;
  const { relation, mode, other } = choice;
  if ((relation === "father" || relation === "mother") && fam.filter((m) => m.role === "parent").length >= 2) {
    toast("Ta osoba ma już dwoje rodziców.", true); return false;
  }
  const link = (rid) => call("link_relative", { personId: person.id, relativeId: rid, relation, otherParentId: other });
  if (mode === "existing") {
    const id = await pickPerson(new Set([person.id, ...fam.map((m) => m.person.id)]));
    if (!id) return false;
    await link(id); await loadPersons(); toast("Dodano powiązanie.");
    return true;
  }
  let done = false;
  await personForm(null, { prefill: prefillFor(person, relation), afterSave: async (saved) => { await link(saved.id); done = true; } });
  return done;
}

// Kolejność jak w wersji C#: rodzice, małżonkowie wg daty ślubu, dzieci wg daty urodzenia (starsze wyżej, bez daty na końcu; stabilnie).
const birthKey = (p) => { const k = DateEntry.sortKey(p.birth_date); return k !== Number.MAX_SAFE_INTEGER ? k : (p.birth_year ? p.birth_year * 10000 : k); };
function sortFamily(list) {
  const rank = { parent: 0, spouse: 1, child: 2 };
  const key = (m) => (m.role === "spouse" ? DateEntry.sortKey(m.date) : m.role === "child" ? birthKey(m.person) : 0);
  return list.map((m, i) => [m, i]).sort((a, b) => (rank[a[0].role] - rank[b[0].role]) || (key(a[0]) - key(b[0])) || (a[1] - b[1])).map((x) => x[0]);
}
function familyPane(ov, person, navigate) {
  const pane = ov.querySelector('[data-pane="family"]');
  pane.innerHTML = `<div class="minitable" style="max-height:300px"><table><thead><tr><th>Relacja</th><th>Osoba</th><th>Lata</th><th>Ślub</th></tr></thead><tbody></tbody></table>
    <div class="empty" style="display:none;padding:18px">Brak powiązanych osób.</div></div>
    <div class="btnrow"><button data-a="add" class="primary">Dodaj krewnego…</button><button data-a="open">Otwórz osobę</button>
    <button data-a="marriage">Dane ślubu…</button><button data-a="del" class="danger">Usuń powiązanie</button></div>
    <div class="hint" style="margin-top:6px">Dwuklik na osobie otwiera jej formularz (z pytaniem o zapis zmian). Usunięcie powiązania nie usuwa samej osoby.</div>`;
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
    if (!(await askConfirm("Usuń powiązanie", `Usunąć powiązanie: ${roleLabel(m).toLowerCase()} <b>${esc(m.person.last_name)} ${esc(m.person.first_name)}</b>? Sama osoba zostaje w drzewie.`, "Usuń", true))) return;
    await call("unlink_relative", { relationshipId: m.relationship_id }); load();
  };
  pane.querySelector("[data-a=marriage]").onclick = async () => {
    const m = current(); if (!m || m.role !== "spouse") return;
    const r = await openDialog({
      title: "Dane ślubu", bodyHtml: `<div class="grid"><div><label>Data ślubu (wolny tekst)</label><input data-k="date" placeholder="np. 12 maja 1948"></div>
        <div><label>Miejsce ślubu</label><input data-k="place"></div><div class="full"><label>Uwagi</label><input data-k="notes"></div></div>`,
      onOpen: (ov2) => { for (const el of ov2.querySelectorAll("[data-k]")) el.value = m[el.dataset.k] ?? ""; },
      buttons: [{ id: "no", label: "Anuluj" }, { id: "ok", label: "Zapisz", cls: "primary",
        collect: (ov2) => Object.fromEntries([...ov2.querySelectorAll("[data-k]")].map((el) => [el.dataset.k, el.value])),
        action: (v) => call("update_marriage", { relationshipId: m.relationship_id, date: v.date, place: v.place, notes: v.notes }) }],
    });
    if (r && r !== "no") load();
  };
  return load();
}

// ---------- formularz osoby ----------
async function personForm(person, opts = {}) {
  const isNew = !person;
  const base = person ?? { id: crypto.randomUUID(), first_name: "", last_name: "", maiden_name: "", gender: "Unknown", birth_date: "", birth_year: null,
    birth_place: "", birth_country: "", birth_voivodeship: "", death_date: "", death_place: "", death_country: "", death_voivodeship: "", death_cemetery: "", notes: "",
    birth_street: "", birth_house_number: "", birth_flat_number: "", death_street: "", death_house_number: "", death_flat_number: "",
    ...(opts.prefill ?? {}) };
  const need = isNew ? 'disabled title="Najpierw zapisz osobę"' : "";
  const body = `<div class="tabs" style="margin:-8px -20px 12px">
      <button class="tab on" data-tab="basic">Dane podstawowe</button>
      <button class="tab" data-tab="timeline" ${need}>${esc(t("tab.timeline"))}</button>
      <button class="tab" data-tab="family" ${need}>Rodzina</button>
      <button class="tab" data-tab="places" ${need}>Miejsca zamieszkania</button>
      <button class="tab" data-tab="facts" ${need}>${esc(t("tab.facts"))}</button>
      <button class="tab" data-tab="research" ${need}>${esc(t("tab.research"))}</button>
      <button class="tab" data-tab="comments" ${need}>${esc(t("tab.comments"))}</button>
      <button class="tab" data-tab="files" ${need}>Zdjęcia i dokumenty</button></div>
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
    if (!p.first_name.trim() && !p.last_name.trim()) { toast("Podaj imię lub nazwisko.", true); return undefined; }
    return p;
  };
  const isDirty = (ov) => [...ov.querySelectorAll('[data-pane="basic"] [data-k]')].some((el) => !el.disabled && el.value !== String(base[el.dataset.k] ?? ""));
  const persist = async (p) => {
    const r = await call("save_person", { treeId: state.treeId, person: p, isNew });
    state.selectedId = r.person.id;
    r.warnings.forEach((w) => toast(w, true));
    if (!r.warnings.length) toast(isNew ? "Dodano osobę." : "Zapisano zmiany.");
    if (opts.afterSave) { try { await opts.afterSave(r.person); } catch (e) { toast("Osoba zapisana, ale powiązanie się nie udało: " + e, true); } }
    return r.person;
  };
  let navTarget = null;
  const res = await openDialog({
    title: isNew ? "Nowa osoba" : `Edycja: ${base.last_name} ${base.first_name}`, wide: true, fixed: true, cls: "person", bodyHtml: body,
    onOpen: (ov) => {
      for (const el of ov.querySelectorAll("[data-k]")) el.value = base[el.dataset.k] ?? "";
      ov.querySelectorAll("[data-date]").forEach((box) => DateEntry.attach(box, ov.querySelector(`[data-k="${box.dataset.date}"]`)));
      if (!isNew) refreshBadges(ov, base.id);
      ov.querySelectorAll("[data-search]").forEach((b) => (b.onclick = () => searchDialog(ov, b.dataset.search)));
      ov.querySelector('[data-k="birth_date"]').addEventListener("input", () => sync(ov));
      sync(ov);
      const navigate = async (id) => {
        if (isDirty(ov)) {
          const c = await askChoice("Niezapisane zmiany", "Ta osoba ma niezapisane zmiany. Zapisać je przed przejściem do innej osoby?",
            [{ id: "cancel", label: "Anuluj" }, { id: "discard", label: "Nie zapisuj" }, { id: "save", label: "Zapisz i przejdź", cls: "primary" }]);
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
        if (name === "family") familyPane(ov, base, navigate);          // odświeżana przy każdym wejściu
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
      // Otwarcie od razu na wybranej zakładce (menu „Badania…”): dopiero PO podpięciu obsługi zakładek.
      if (opts.tab && !isNew) ov.querySelector(`[data-tab="${opts.tab}"]`)?.click();
    },
    buttons: [{ id: "no", label: "Zamknij" }, { id: "ok", label: "Zapisz", cls: "primary", collect, action: persist }],
  });
  if (navTarget) {
    const target = await call("get_person", { id: navTarget });
    if (target) await personForm(target);
  }
  await loadPersons();
}

// ---------- start ----------
(async function init() {
  try {
    const inf = await invoke("info");
    try { state.defaultTreeId = await invoke("get_default_tree"); } catch { state.defaultTreeId = null; }
    await loadTrees();
  } catch (e) { toast("Nie udało się uruchomić: " + e, true); }
})();
