// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Windows from the Options menu: database backups, online services, the database and file location.
// Depends on base.js (and the following basic files) (openDialog, askConfirm, call, toast, invoke, $, esc) and i18n.js (t).

const fmtMb = (bytes) => (bytes / 1048576).toFixed(bytes < 1048576 ? 2 : 1) + " MB";
const pickFolder = (title) => window.__TAURI__.dialog.open({ title, directory: true, multiple: false });

// ---------- database backups ----------
async function backupDialog() {
  const info = await call("get_backup_info");
  const s = info.settings;
  const num = (id, label, val) => `<div><label>${esc(label)}</label><input type="number" min="0" id="${id}" value="${val}"></div>`;
  const rows = (files) => files.length
    ? files.map((f) => `<tr><td>${esc(f.name)}</td><td>${esc(f.created)}</td><td>${fmtMb(f.size)}</td><td>${f.manual ? esc(t("bk.manual")) : ""}</td></tr>`).join("")
    : `<tr><td colspan="4" class="hint">${esc(t("bk.none"))}</td></tr>`;
  const res = await openDialog({
    title: t("m.backup").replace("…", ""), wide: true,
    bodyHtml: `<label class="radios"><input type="checkbox" id="bkEnabled" ${s.enabled ? "checked" : ""}> ${esc(t("bk.enabled"))}</label>
      <div class="field" style="margin-top:10px"><label>${esc(t("bk.folder"))}</label>
        <div class="btnrow"><input id="bkFolder" style="flex:1" value="${esc(s.folder)}" placeholder="${esc(info.default_folder)}"><button id="bkPick">${esc(t("pick"))}</button></div>
        <div class="hint">${esc(t("bk.folderHint"))}</div></div>
      <div class="grid" style="grid-template-columns:repeat(3,1fr);margin-top:10px">
        ${num("bkCount", t("bk.keepCount"), s.keep_count)}${num("bkDays", t("bk.keepDays"), s.keep_days)}${num("bkMonths", t("bk.keepMonths"), s.keep_months)}</div>
      <div class="hint">${esc(t("bk.keepHint"))}</div>
      <div class="btnrow" style="margin:12px 0"><button id="bkNow" class="primary">${esc(t("bk.now"))}</button><span id="bkMsg" class="hint"></span></div>
      <div class="minitable"><table><thead><tr><th>${esc(t("bk.file"))}</th><th>${esc(t("bk.date"))}</th><th>${esc(t("bk.size"))}</th><th></th></tr></thead><tbody id="bkList">${rows(info.files)}</tbody></table></div>`,
    buttons: [
      { id: "no", label: t("cancel") },
      { id: "ok", label: t("save"), cls: "primary",
        collect: (ov) => ({
          enabled: ov.querySelector("#bkEnabled").checked, folder: ov.querySelector("#bkFolder").value.trim(),
          keep_count: +ov.querySelector("#bkCount").value || 0, keep_days: +ov.querySelector("#bkDays").value || 0, keep_months: +ov.querySelector("#bkMonths").value || 0,
        }),
        action: (v) => call("save_backup_settings", { settings: v }) },
    ],
    onOpen: (ov) => {
      ov.querySelector("#bkPick").onclick = async () => { const p = await pickFolder(t("bk.folder")); if (p) ov.querySelector("#bkFolder").value = p; };
      ov.querySelector("#bkNow").onclick = async () => {
        const msg = ov.querySelector("#bkMsg"); msg.textContent = "…";
        try {
          // First save the current settings, so the backup goes to the given folder.
          await invoke("save_backup_settings", { settings: {
            enabled: ov.querySelector("#bkEnabled").checked, folder: ov.querySelector("#bkFolder").value.trim(),
            keep_count: +ov.querySelector("#bkCount").value || 1, keep_days: +ov.querySelector("#bkDays").value || 0, keep_months: +ov.querySelector("#bkMonths").value || 0 } });
          const f = await invoke("backup_now", { suffix: null });
          msg.textContent = t("bk.done", { name: f.name });
          ov.querySelector("#bkList").innerHTML = rows((await invoke("get_backup_info")).files);
        } catch (e) { msg.textContent = String(e); }
      };
    },
  });
  if (res && res !== "no") toast(t("bk.saved"));
}

// ---------- serwisy internetowe ----------
const SVC_CATS = ["search", "grave"];
async function serviceEditDialog(svc) {
  return openDialog({
    title: t(svc ? "svc.edit" : "svc.add"),
    bodyHtml: `<div class="field"><label>${esc(t("svc.name"))}</label><input id="svName" value="${esc(svc?.name ?? "")}"></div>
      <div class="field" style="margin-top:8px"><label>${esc(t("svc.kind"))}</label><select id="svCat">${SVC_CATS.map((c) => `<option value="${c}" ${svc?.category === c ? "selected" : ""}>${esc(t("svc.cat." + c))}</option>`).join("")}</select></div>
      <div class="field" style="margin-top:8px"><label>${esc(t("svc.template"))}</label><textarea id="svUrl" style="min-height:64px">${esc(svc?.url_template ?? "")}</textarea></div>
      <div class="hint" style="white-space:pre-wrap">${esc(t("svc.help"))}</div>`,
    buttons: [
      { id: "no", label: t("cancel") },
      { id: "ok", label: "OK", cls: "primary", collect: (ov) => {
        const name = ov.querySelector("#svName").value.trim(), url = ov.querySelector("#svUrl").value.trim();
        if (!name || !url) { toast(t("svc.required"), true); return undefined; }
        return { name, url_template: url, category: ov.querySelector("#svCat").value, enabled: svc?.enabled ?? true };
      } },
    ],
  });
}

async function servicesDialog() {
  let list = await call("get_services");
  const body = () => `<div class="minitable" style="max-height:380px"><table><thead><tr><th></th><th>${esc(t("svc.kind"))}</th><th>${esc(t("svc.name"))}</th><th>${esc(t("svc.template"))}</th><th></th></tr></thead><tbody>
    ${list.map((s, i) => `<tr><td><input type="checkbox" data-en="${i}" ${s.enabled ? "checked" : ""} style="width:auto"></td><td>${esc(t("svc.cat." + s.category))}</td><td>${esc(s.name)}</td>
      <td title="${esc(s.url_template)}" style="max-width:260px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(s.url_template)}</td>
      <td style="white-space:nowrap"><button data-ed="${i}">${esc(t("btn.edit"))}</button> <button data-rm="${i}" class="danger">${esc(t("btn.delTreeShort"))}</button></td></tr>`).join("")}</tbody></table></div>
    <div class="btnrow"><button id="svAdd">${esc(t("svc.add"))}</button><button id="svReset">${esc(t("svc.reset"))}</button></div>`;
  await openDialog({
    title: t("m.services").replace("…", ""), wide: true, bodyHtml: `<div id="svBody">${body()}</div>`,
    buttons: [
      { id: "no", label: t("cancel") },
      { id: "ok", label: t("save"), cls: "primary", collect: () => list, action: (v) => call("save_services", { list: v }) },
    ],
    onOpen: (ov) => {
      const host = ov.querySelector("#svBody");
      const redraw = () => { host.innerHTML = body(); };
      host.addEventListener("change", (e) => { const i = e.target.dataset?.en; if (i !== undefined) list[+i].enabled = e.target.checked; });
      host.addEventListener("click", async (e) => {
        const b = e.target.closest("button"); if (!b) return;
        if (b.dataset.ed !== undefined) { const r = await serviceEditDialog(list[+b.dataset.ed]); if (r && r !== "no") { list[+b.dataset.ed] = r; redraw(); } }
        else if (b.dataset.rm !== undefined) { list.splice(+b.dataset.rm, 1); redraw(); }
        else if (b.id === "svAdd") { const r = await serviceEditDialog(null); if (r && r !== "no") { list.push(r); redraw(); } }
        else if (b.id === "svReset") { if (await askConfirm(t("svc.reset"), esc(t("svc.resetAsk")), t("svc.reset"))) { list = await invoke("default_services"); redraw(); } }
      });
    },
  });
}

// ---------- the database and file location ----------
async function databaseDialog() {
  const loc = await call("get_location");
  let pending = ""; // the new folder for the people's files chosen
  let pendingDb = ""; // the new folder for the database chosen
  const cloud = (p) => /onedrive|dropbox|google ?drive|icloud|\\box\\|\\mega\\/i.test(p || "");
  await openDialog({
    title: t("m.database").replace("…", ""), wide: true,
    bodyHtml: `<div class="grid">
        <div class="full"><label>${esc(t("db.engine"))}</label><b>SQLite</b> <span class="hint">${esc(t("db.engineHint", { v: loc.schema_version }))}</span></div>
        <div class="full"><label>${esc(t("db.file"))}</label><div>${esc(loc.db_file)} <span class="hint">(${loc.db_megabytes.toFixed(1)} MB)</span></div></div>
        <div class="full btnrow"><button id="dbCheck">${esc(t("db.check"))}</button><span id="dbCheckMsg" class="hint"></span></div>
        <div class="section">${esc(t("db.location"))}</div>
        <div class="full"><label>${esc(t("db.dataDir"))}</label><div>${esc(loc.data_dir)} <span class="hint">${loc.custom ? esc(t("db.custom")) : esc(t("db.default"))}</span></div>
          <div class="hint">${esc(t("db.dataHint"))}</div></div>
        <div class="full btnrow"><button id="dbPick">${esc(t("db.change"))}</button><b id="dbNew"></b></div>
        <div class="full"><label>${esc(t("db.dbDir"))}</label><div>${esc(loc.db_dir)}</div>
          <div class="hint">${esc(t("db.dbDirHint"))}</div></div>
        <div class="full btnrow"><button id="dbPickDb">${esc(t("db.changeDb"))}</button><b id="dbNewDb"></b></div>
        <div class="full"><label class="radios"><input type="checkbox" id="dbCopy" checked> ${esc(t("db.copy"))}</label>
          <div class="hint">${esc(t("db.copyHint"))}</div></div>
        <div class="full btnrow"><button id="dbApply" class="primary" disabled>${esc(t("db.apply"))}</button>
          ${loc.custom ? `<button id="dbReset">${esc(t("db.resetDefault"))}</button>` : ""}</div>
        <div class="full hint">${esc(t("db.network"))}</div>
      </div>`,
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
    onOpen: (ov) => {
      ov.querySelector("#dbCheck").onclick = async () => {
        const m = ov.querySelector("#dbCheckMsg"); m.textContent = "…";
        try { const p = await invoke("check_integrity"); m.textContent = p.length ? t("db.problems", { n: p.length }) + " " + p.slice(0, 3).join("; ") : t("db.ok"); }
        catch (e) { m.textContent = String(e); }
      };
      ov.querySelector("#dbPick").onclick = async () => {
        const p = await pickFolder(t("db.change"));
        if (p) { pending = p; ov.querySelector("#dbNew").textContent = p; ov.querySelector("#dbApply").disabled = false; }
      };
      ov.querySelector("#dbPickDb").onclick = async () => {
        const p = await pickFolder(t("db.changeDb"));
        if (p) { pendingDb = p; ov.querySelector("#dbNewDb").textContent = p; ov.querySelector("#dbApply").disabled = false; }
      };
      const finish = async (path, copy, dbPath) => {
        const r = await call("set_location", { path, copyData: copy, dbPath });
        toast(copy ? t("db.copied", { files: r.files, mb: r.megabytes.toFixed(1) }) : t("db.saved"));
        if (await askConfirm(t("db.restartTitle"), esc(t("db.restartAsk")), t("db.restart"))) await invoke("restart_app");
      };
      ov.querySelector("#dbApply").onclick = async () => {
        if (!pending && !pendingDb) return;
        const copy = ov.querySelector("#dbCopy").checked;
        // what stays unchanged keeps its current value (a separate database folder must not silently join the files)
        const path = pending || loc.data_dir;
        const dbPath = pendingDb || (loc.db_dir !== loc.data_dir ? loc.db_dir : "");
        const dir = [pending, pendingDb].filter(Boolean).join(" + ");
        const warn = cloud(dbPath || path) ? `<p><b>${esc(t("db.cloudWarn"))}</b></p>` : "";
        if (await askConfirm(t("db.apply"), warn + esc(t(copy ? "db.confirmCopy" : "db.confirmUse", { dir })), t("db.apply"))) await finish(path, copy, dbPath);
      };
      const reset = ov.querySelector("#dbReset");
      if (reset) reset.onclick = async () => { if (await askConfirm(t("db.resetDefault"), esc(t("db.confirmReset", { dir: loc.default_dir })), t("db.resetDefault"))) await finish("", false, ""); };
    },
  });
}

// ---------- the welcome window (the first start on an account) ----------
// Shown once, right after the program chose the default places for the data; "Change…" opens the location window.
async function welcomeDialog(w) {
  const lines = [
    `<p>${esc(t("welcome.intro"))}</p>`,
    `<p><b>${esc(t("welcome.files"))}</b><br>${esc(w.data_dir)}<br><span class="hint">${esc(t("welcome.filesHint"))}</span></p>`,
    `<p><b>${esc(t("welcome.db"))}</b><br>${esc(w.db_dir)}<br><span class="hint">${esc(t("welcome.dbHint"))}</span></p>`,
  ];
  if (w.db_fallback) lines.push(`<p class="hint"><b>${esc(t("welcome.fallback"))}</b></p>`);
  else if (!w.restricted) lines.push(`<p class="hint"><b>${esc(t("welcome.notRestricted"))}</b></p>`);
  lines.push(`<p class="hint">${esc(t("welcome.security"))}</p>`);
  const pick = await openDialog({
    title: t("welcome.title"), wide: true, bodyHtml: lines.join(""),
    buttons: [{ id: "change", label: t("welcome.change") }, { id: "ok", label: t("welcome.ok"), cls: "primary" }],
  });
  if (pick === "change") await databaseDialog();
}
