// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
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
// Right click: choose the default tree. It acts on the clicked tree and does not switch the open one.
$("trees").addEventListener("contextmenu", (e) => {
  const li = e.target.closest("li"); if (!li) return;
  e.preventDefault();
  const isDefault = li.dataset.id === state.defaultTreeId;
  showCtx(e, `<button data-default-tree="${li.dataset.id}"${isDefault ? " disabled" : ""}>${esc(t(isDefault ? "ctx.isDefaultTree" : "ctx.setDefaultTree"))}</button>`);
});
// A "Folder on disk" field: free text with suggestions of existing folders that no tree uses yet
// (e.g. a tree copied from an earlier version). Empty = a folder named after the tree.
async function folderFieldHtml(id) {
  let free = [];
  try { free = (await call("data_folders")).filter((f) => !f.used_by); } catch { /* suggestions are optional */ }
  const options = free.map((f) => `<option value="${esc(f.name)}">${f.surnames ? esc(t("trees.folderCount", { n: f.surnames })) : ""}</option>`).join("");
  return `<div class="field" style="margin-top:12px"><label>${esc(t("trees.folderLabel"))}</label>
      <input id="${id}" list="${id}List" placeholder="${esc(t("trees.folderPh"))}" autocomplete="off"><datalist id="${id}List">${options}</datalist>
      <div class="hint">${esc(t("trees.folderHint"))}</div></div>`;
}
$("btnNewTree").onclick = async () => {
  const folderHtml = await folderFieldHtml("newTreeFolder");
  const res = await openDialog({
    title: t("trees.newTitle"),
    bodyHtml: `<div class="field"><label>${esc(t("trees.name"))}</label><input id="newTreeName" placeholder="${esc(t("trees.namePh"))}"></div>${folderHtml}`,
    buttons: [{ id: "no", label: t("common.cancel") }, { id: "ok", label: t("trees.create"), cls: "primary",
      collect: (ov) => {
        const name = ov.querySelector("#newTreeName").value.trim();
        if (!name) { toast(t("trees.needName"), true); return undefined; }
        return { name, folder: ov.querySelector("#newTreeFolder").value.trim() || null };
      } }],
    onOpen: (ov) => ov.querySelector("#newTreeName").addEventListener("keydown", (e) => { if (e.key === "Enter") ov.querySelector('[data-id="ok"]').click(); }),
  });
  if (!res || res === "no") return;
  const created = await call("create_tree", { name: res.name, folder: res.folder });
  toast(t("trees.created", { name: created.name }));
  await loadTrees(created.id);
};
$("btnDelTree").onclick = async () => {
  const tree = state.trees.find((x) => x.id === state.treeId);
  if (!tree) return;
  const res = await openDialog({
    title: t("trees.delTitle"),
    bodyHtml: `<p>${t("trees.delBody", { name: esc(tree.name) })}</p>
      <div class="field"><label>${esc(t("trees.delConfirm"))}</label><input id="dlgText"></div>`,
    buttons: [{ id: "no", label: t("common.cancel") }, { id: "ok", label: t("trees.delTitle"), cls: "primary danger",
      collect: (ov) => ov.querySelector("#dlgText").value.trim() === tree.name ? "ok" : (toast(t("trees.mismatch"), true), undefined) }],
  });
  if (res !== "ok") return;
  const r = await call("delete_tree", { treeId: tree.id });
  toast(t("trees.deleted", { removed: r.removed, detached: r.detached }));
  state.treeId = null;
  await loadTrees();
};

// ---------- .genpak packages ----------
const genpakFilter = () => [{ name: t("pack.filter"), extensions: ["genpak"] }];
$("btnExport").onclick = async () => {
  const path = await window.__TAURI__.dialog.save({ title: t("pack.saveTitle"), defaultPath: "nosse.genpak", filters: genpakFilter() });
  if (!path) return;
  const r = await call("export_genpak", { path });
  toast(t("pack.saved", { files: r.files, mb: r.megabytes.toFixed(1) }));
  if (r.missing.length) toast(t("pack.missing", { n: r.missing.length, first: r.missing[0] }), true);
  else if (r.hash_mismatch.length) toast(t("pack.changed", { n: r.hash_mismatch.length, first: r.hash_mismatch[0] }), true);
};
$("btnImport").onclick = async () => {
  const path = await window.__TAURI__.dialog.open({ title: t("pack.pick"), multiple: false, filters: genpakFilter() });
  if (!path) return;
  const ok = await askConfirm(t("pack.importTitle"), esc(t("pack.importAsk")), t("pack.importBtn"));
  if (!ok) return;
  const files = await call("import_genpak", { path });
  toast(t("pack.imported", { n: files }));
  state.treeId = null;
  await loadTrees();
};

// ---------- comparing and merging with a package ----------
const tableName = (k) => tv("sync.table." + k) ?? k;
const fieldName = (f) => tv("sync.field." + f) ?? f;
const showVal = (v) => (v === null || v === undefined || v === "" ? t("sync.empty") : String(v).length > 80 ? String(v).slice(0, 80) + "…" : String(v));
const kindName = (k) => tv("sync.kind." + k) ?? k;

function planReport(plan) {
  const L = [t("sync.rep.head", { src: plan.partner_platform, created: plan.pack_created_at }), ""];
  if (!plan.has_base) L.push(t("sync.rep.nobase"), "");
  L.push(t("sync.rep.summary"));
  for (const c of plan.counts) L.push(t("sync.rep.line", { table: tableName(c.table), same: c.same, remote_only: c.remote_only, local_only: c.local_only, remote_changed: c.remote_changed, local_changed: c.local_changed, conflicts: c.conflicts }) + (c.duplicates ? t("sync.rep.dups", { n: c.duplicates }) : ""));
  for (const kind of ["conflict", "remote_changed", "remote_only", "local_changed", "local_only"]) {
    const rows = plan.records.filter((r) => r.kind === kind);
    if (!rows.length) continue;
    L.push("", `${kindName(kind).toUpperCase()} (${rows.length}):`);
    for (const r of rows) {
      L.push(`  [${tableName(r.table)}] ${r.label}`);
      if (kind !== "remote_only" && kind !== "local_only") for (const f of r.fields) L.push(t("sync.rep.field", { field: fieldName(f.field), local: showVal(f.local), remote: showVal(f.remote), resolution: f.resolution }));
    }
  }
  return L.join("\n");
}

async function syncWithPack(given) {
  const path = typeof given === "string" ? given
    : await window.__TAURI__.dialog.open({ title: t("sync.pickTitle"), multiple: false, filters: genpakFilter() });
  if (!path) return;
  const plan = await call("sync_plan", { path });
  const incoming = plan.records.filter((r) => r.kind === "remote_only" || r.kind === "remote_changed");
  const conflicts = plan.records.filter((r) => r.kind === "conflict");
  const ours = plan.records.filter((r) => r.kind === "local_changed" || r.kind === "local_only");
  const detail = (r) => r.fields.map((f) => `<div class="hint">${esc(fieldName(f.field))}: ${esc(showVal(f.local))} → <b>${esc(showVal(f.remote))}</b></div>`).join("");
  const summary = `<div class="minitable"><table><thead><tr><th>${esc(t("sync.colData"))}</th><th>${esc(t("sync.colSame"))}</th><th>${esc(t("sync.colNew"))}</th><th>${esc(t("sync.colOnlyHere"))}</th><th>${esc(t("sync.colChangedPkg"))}</th><th>${esc(t("sync.colChangedHere"))}</th><th>${esc(t("sync.colConflicts"))}</th></tr></thead><tbody>
    ${plan.counts.map((c) => `<tr><td>${esc(tableName(c.table))}</td><td>${c.same}</td><td>${c.remote_only}</td><td>${c.local_only}</td><td>${c.remote_changed}</td><td>${c.local_changed}</td><td>${c.conflicts ? "<b>" + c.conflicts + "</b>" : 0}</td></tr>`).join("")}</tbody></table></div>`;
  const incomingHtml = incoming.length ? `<h4>${esc(t("sync.incoming", { n: incoming.length }))}</h4><div class="minitable" style="max-height:220px"><table><tbody>
    ${incoming.map((r) => `<tr><td style="width:28px"><input type="checkbox" data-take="${esc(r.key)}" checked style="width:auto"></td><td>${esc(tableName(r.table))}</td><td>${esc(r.label)}</td>
      <td class="hint">${esc(kindName(r.kind))}${r.kind === "remote_changed" ? "<details><summary>" + esc(t("sync.whatChanges")) + "</summary>" + detail(r) + "</details>" : ""}</td></tr>`).join("")}</tbody></table></div>` : "";
  const conflictHtml = conflicts.length ? `<h4>${esc(t("sync.conflictsHead", { n: conflicts.length }))}</h4>
    ${conflicts.map((r) => `<div class="minitable" style="padding:8px 10px" data-conflict="${esc(r.key)}"><div><b>${esc(tableName(r.table))}: ${esc(r.label)}</b>
      <label class="hint" style="margin-left:12px"><input type="checkbox" data-skip="${esc(r.key)}" style="width:auto"> ${esc(t("sync.skipRecord"))}</label></div>
      ${r.fields.filter((f) => f.resolution === "conflict").map((f, i) => `<div style="margin-top:6px"><span class="hint">${esc(fieldName(f.field))}</span><div class="radios">
        <label><input type="radio" name="c_${esc(r.key)}_${esc(f.field)}" value="local" ${f.suggested === "local" ? "checked" : ""}> ${esc(t("sync.ours", { v: showVal(f.local) }))}</label>
        <label><input type="radio" name="c_${esc(r.key)}_${esc(f.field)}" value="remote" ${f.suggested === "remote" ? "checked" : ""}> ${esc(t("sync.theirs", { v: showVal(f.remote) }))}</label></div></div>`).join("")}
      ${r.fields.filter((f) => f.resolution !== "conflict").length ? `<div class="hint" style="margin-top:6px">${esc(t("sync.autoMerged", { fields: r.fields.filter((f) => f.resolution !== "conflict").map((f) => fieldName(f.field)).join(", ") }))}</div>` : ""}</div>`).join("")}` : "";
  const oursHtml = ours.length ? `<details style="margin-top:10px"><summary class="hint">${esc(t("sync.oursSummary", { n: ours.length }))}</summary><div class="hint">${ours.slice(0, 200).map((r) => esc(tableName(r.table) + ": " + r.label)).join("<br>")}${ours.length > 200 ? "<br>…" : ""}</div></details>` : "";
  const body = `<div class="hint" style="margin-bottom:8px">${esc(t("sync.source", { src: plan.partner_platform, created: plan.pack_created_at.slice(0, 16).replace("T", " ") }))}</div>
    ${plan.has_base ? "" : `<div class="hint" style="color:var(--danger);margin-bottom:8px">${esc(t("sync.firstTime"))}</div>`}
    ${summary}${incomingHtml}${conflictHtml}${oursHtml}`;
  const nothing = !incoming.length && !conflicts.length;
  const res = await openDialog({
    title: t("sync.title"), wide: true, bodyHtml: nothing ? body + `<p style="margin-top:12px"><b>${esc(t("sync.nothing"))}</b></p>` : body,
    buttons: [{ id: "report", label: t("sync.saveReport"), action: async () => {
        const saved = await call("save_text_file", { title: t("sync.reportTitle"), fileName: t("sync.reportFile"), filterName: t("sync.textFilter"), extension: "txt", text: planReport(plan) });
        if (saved) toast(t("sync.reportSaved"));
        throw new Error("stay");   // the window stays open
      } },
      { id: "no", label: t("common.close") },
      ...(nothing ? [] : [{ id: "ok", label: t("sync.apply"), cls: "primary",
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
  const lines = [t("sync.added", { n: out.added }), t("sync.updated", { n: out.updated })];
  if (out.skipped) lines.push(t("sync.skipped", { n: out.skipped }));
  if (out.files_copied) lines.push(t("sync.filesCopied", { n: out.files_copied }));
  if (out.folders_created) lines.push(t("sync.foldersCreated", { n: out.folders_created }));
  if (out.warnings.length) lines.push(t("sync.warnings", { n: out.warnings.length, list: out.warnings.slice(0, 20).map(esc).join("<br>") }));
  await openDialog({ title: t("sync.done"), bodyHtml: `<p>${lines.join("<br>")}</p>`, buttons: [{ id: "ok", label: t("common.ok"), cls: "primary" }] });
  await loadTrees();
}
$("btnSync").onclick = () => syncWithPack();

// ---------- exchange through a shared folder ----------
async function exchangeDialog() {
  let packs = [], dir = await call("get_exchange_dir"), closeFn = null;
  const label = { linux: "Linux", windows: "Windows", macos: "macOS" };
  const render = (ov) => {
    ov.querySelector("#exDir").textContent = dir || t("ex.none");
    ov.querySelector("#exPublish").disabled = !dir;
    const others = packs.filter((p) => !p.mine), mine = packs.filter((p) => p.mine);
    ov.querySelector("#exList").innerHTML = !dir ? `<div class="empty">${esc(t("ex.pickHint"))}</div>`
      : (others.length ? `<table><thead><tr><th>${esc(t("ex.colFrom"))}</th><th>${esc(t("ex.colCreated"))}</th><th>${esc(t("ex.colSize"))}</th><th></th></tr></thead><tbody>${others.map((p) =>
        `<tr><td>${esc(label[p.platform] ?? p.platform)}</td><td>${esc(p.created_at.slice(0, 16).replace("T", " "))}</td><td>${p.megabytes.toFixed(1)} MB</td>
         <td><button data-pack="${esc(p.path)}" class="primary">${esc(t("ex.compare"))}</button></td></tr>`).join("")}</tbody></table>`
        : `<div class="empty">${esc(t("ex.noPacks"))}</div>`)
      + (mine.length ? `<div class="hint" style="padding:6px 10px">${esc(t("ex.mine", { when: mine[0].created_at.slice(0, 16).replace("T", " ") }))}</div>` : "");
  };
  const refresh = async (ov) => { packs = dir ? await call("exchange_list").catch(() => []) : []; render(ov); };
  await openDialog({
    title: t("ex.title"), wide: true,
    bodyHtml: `<div class="field"><label>${esc(t("ex.folder"))}</label><div class="btnrow"><b id="exDir"></b><span class="spacer"></span><button id="exPick">${esc(t("ex.change"))}</button></div>
      <div class="hint">${esc(t("ex.hint"))}</div></div>
      <div class="btnrow" style="margin:12px 0"><button id="exPublish" class="primary">${esc(t("ex.publish"))}</button><span class="hint">${esc(t("ex.replaces"))}</span></div>
      <div class="field"><label>${esc(t("ex.others"))}</label></div><div class="minitable" id="exList" style="max-height:260px"></div>`,
    onOpen: (ov) => {
      closeFn = () => ov.querySelector("[data-id=ok]").click();
      ov.querySelector("#exPick").onclick = async () => {
        const p = await window.__TAURI__.dialog.open({ title: t("ex.pickTitle"), directory: true, multiple: false });
        if (!p) return;
        await call("set_exchange_dir", { path: p }); dir = p; await refresh(ov);
      };
      ov.querySelector("#exPublish").onclick = async () => {
        ov.querySelector("#exPublish").disabled = true;
        try {
          const r = await call("exchange_publish");
          toast(t("ex.sent", { files: r.files, mb: r.megabytes.toFixed(1) }));
          if (r.missing.length) toast(t("ex.missing", { n: r.missing.length }), true);
        } catch { /* the message was already shown */ }
        await refresh(ov);
      };
      ov.querySelector("#exList").addEventListener("click", (e) => {
        const b = e.target.closest("[data-pack]"); if (!b) return;
        ov.dataset.go = b.dataset.pack; closeFn();
      });
      refresh(ov);
    },
    buttons: [{ id: "ok", label: t("common.close"), cls: "primary", collect: (ov) => ov.dataset.go || "done" }],
  }).then(async (res) => { if (res && res !== "done") await syncWithPack(res); });
}
$("btnExchange").onclick = exchangeDialog;
