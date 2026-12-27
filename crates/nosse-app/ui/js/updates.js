// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Updates: the "Check for updates" window, checking at startup (at most once a day), a warning about a database from a newer version.
// THE SAME file is in Nosse Foto (crates/nosse-photo-app/ui/js/updates.js) — change both. Needs: invoke, t, esc, toast.
// We build the window ourselves (overlay/dialog classes from app.css), because during a download it must stay open and change its buttons.

function updOverlay(title) {
  const ov = document.createElement("div");
  ov.className = "overlay";
  ov.innerHTML = `<div class="dialog wide" role="dialog" aria-modal="true"><h3><span>${esc(title)}</span></h3><div class="body"></div><div class="actions"></div></div>`;
  document.body.appendChild(ov);
  return { ov, body: ov.querySelector(".body"), actions: ov.querySelector(".actions"), close: () => ov.remove() };
}
function updButtons(d, list) {
  d.actions.innerHTML = "";
  for (const b of list) {
    const el = document.createElement("button");
    el.textContent = b.label; if (b.cls) el.className = b.cls; el.disabled = !!b.disabled;
    el.onclick = b.run; d.actions.appendChild(el);
  }
}
const updMb = (n) => (n / 1048576).toFixed(1);

// Startup: a confirmation that this version works (update_startup does it), a database warning, and then an update check.
async function updatesStartup() {
  let s;
  try { s = await invoke("update_startup"); } catch { return; }
  if (s.rolled_back) toast(t("up.rolledBack", { v: s.rolled_back }), true);
  if (s.db_newer) {
    const go = await new Promise((resolve) => {
      const d = updOverlay(t("up.dbNewerTitle"));
      d.body.innerHTML = `<p>${esc(t("up.dbNewer", { what: s.db_newer }))}</p><p class="hint">${esc(t("up.dbNewerHint"))}</p>`;
      updButtons(d, [
        { label: t("up.dbQuit"), cls: "primary", run: () => { d.close(); resolve(false); } },
        { label: t("up.dbContinue"), run: () => { d.close(); resolve(true); } },
      ]);
    });
    if (!go) { await invoke("quit_app").catch(() => window.close()); return; }
  }
  try {
    const r = await invoke("update_check", { force: false });
    if (r && r.newer && !r.skipped && !r.rejected) updateDialog(r);
  } catch { /* przy starcie po cichu */ }
}

async function updatesMenu() {
  toast(t("up.checking"));
  let r;
  try { r = await invoke("update_check", { force: true }); } catch (e) { toast(String(e), true); return; }
  if (r) updateDialog(r);
}

async function updateDialog(r) {
  const settings = await invoke("update_settings").catch(() => ({ auto_check: true }));
  const d = updOverlay(t("up.title"));
  const autoBox = `<label class="chk" style="margin-top:10px;display:block"><input type="checkbox" id="upAuto" ${settings.auto_check ? "checked" : ""}> ${esc(t("up.auto"))}</label>`;
  const head = r.newer
    ? `<p><b>${esc(t("up.available", { v: r.latest }))}</b> ${esc(t("up.youHave", { v: r.current }))}${r.date ? " · " + esc(r.date) : ""}${r.installable ? ` · ${updMb(r.size)} MB` : ""}</p>`
    : `<p><b>${esc(t("up.upToDate", { v: r.current }))}</b></p>`;
  const notes = r.newer && r.notes ? `<div style="max-height:260px;overflow:auto;white-space:pre-wrap;border:1px solid var(--line);border-radius:6px;padding:8px 10px;background:var(--panel)">${esc(r.notes)}</div>` : "";
  const warn = r.newer && r.rejected ? `<p class="hint" style="color:var(--danger)">${esc(t("up.wasRejected"))}</p>` : "";
  // who installs a new version depends on where this copy came from (Channel in nosse-update)
  const repo = r.channel === "repository";
  const hint = (key) => `<p class="hint">${esc(t(key))}</p>`;
  const how = repo ? hint("up.repository") + (r.newer ? `<p><code style="user-select:all">sudo apt update &amp;&amp; sudo apt install nosse</code></p>` : "")
    : r.newer ? hint({ package: "up.package", source: "up.source", manual: "up.notInstalled" }[r.channel] || "up.safety") : "";
  d.body.innerHTML = head + warn + notes + how + `<div class="progress" id="upProg" hidden><div id="upBar"></div></div><p class="hint" id="upText"></p>` + (repo ? "" : autoBox);
  if (!repo) d.body.querySelector("#upAuto").onchange = (e) => invoke("update_set_auto", { auto: e.target.checked }).catch(() => {});
  const close = { label: t("up.later"), run: d.close };
  const restart = { label: t("up.restart"), cls: "primary", run: () => invoke("update_restart").catch((e) => toast(String(e), true)) };
  if (!r.newer || repo) { updButtons(d, [{ label: t("common.close"), cls: "primary", run: d.close }]); return; }
  if (r.prepared) { d.body.querySelector("#upText").textContent = t("up.prepared"); updButtons(d, [restart, close]); return; }
  const skip = { label: t("up.skip"), run: async () => { await invoke("update_skip", { version: r.latest }).catch(() => {}); d.close(); } };
  const install = async (withoutBackup) => {
    const ev = window.__TAURI__.event;
    const un = await ev.listen("update-progress", (e) => {
      const p = e.payload; d.body.querySelector("#upBar").style.width = (100 * p.done / Math.max(1, p.total)) + "%";
      d.body.querySelector("#upText").textContent = t("up.downloading", { a: updMb(p.done), b: updMb(p.total) });
    });
    d.body.querySelector("#upProg").hidden = false;
    d.body.querySelector("#upText").textContent = t("up.backingUp");
    updButtons(d, [{ label: t("cancel"), run: () => invoke("update_cancel") }]);
    try {
      const rep = await invoke("update_install", { withoutBackup });
      d.body.querySelector("#upBar").style.width = "100%";
      d.body.querySelector("#upText").textContent = t("up.ready", { b: rep.backup ? rep.backup.split(/[\\/]/).pop() : t("up.noBackup") });
      updButtons(d, [restart, close]);
    } catch (e) {
      const msg = String(e);
      d.body.querySelector("#upProg").hidden = true;
      if (e.code === "upd.backupFailed" && !withoutBackup) {
        d.body.querySelector("#upText").textContent = msg;
        // without a database backup only after TWO deliberate confirmations (as in version 1)
        updButtons(d, [{ label: t("up.later"), cls: "primary", run: d.close }, { label: t("up.noBackupGo"), run: () => {
          updButtons(d, [{ label: t("cancel"), cls: "primary", run: d.close }, { label: t("up.noBackupSure"), run: () => install(true) }]);
          d.body.querySelector("#upText").textContent = t("up.noBackupAsk");
        } }]);
      } else {
        d.body.querySelector("#upText").textContent = msg === "anulowano" ? t("up.cancelled") : msg;
        updButtons(d, [{ label: t("up.retry"), cls: "primary", run: () => install(false) }, close]);
      }
    } finally { un(); }
  };
  updButtons(d, r.installable ? [{ label: t("up.install"), cls: "primary", run: () => install(false) }, skip, close] : [skip, close]);
}
