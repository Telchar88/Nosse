// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Check windows for the current tree (read-only): "Data check (contradictions)" and "Files and folders check".
// A shared list of problems: severity, person, description (translated by code: <prefix>.<code>); a double click opens the person, and after
// closing it the check is recomputed.

async function issueListDialog({ title, command, prefix, hint, repairable = [] }) {
  if (!state.treeId) { toast(t("def.none"), true); return; }
  const sevLabel = { error: t("chk.error"), warning: t("chk.warning"), info: t("chk.info") };
  const message = (i) => t(prefix + "." + i.code, Object.fromEntries(i.args.map((a, n) => ["a" + n, a])));
  await openDialog({
    title, wide: true, fixed: true,
    bodyHtml: `<div class="btnrow" style="margin-bottom:8px"><span id="chkSummary" class="hint"></span><span class="spacer"></span>
        ${repairable.length ? `<button type="button" id="chkRepair" disabled>${esc(t("fck.repair"))}</button>&nbsp;` : ""}<label class="radios"><input type="checkbox" id="chkInfo"> ${esc(t("chk.showInfo"))}</label></div>
      <div class="minitable" style="max-height:none"><table><thead><tr><th style="width:110px">${esc(t("chk.severity"))}</th><th style="width:230px">${esc(t("chk.person"))}</th><th>${esc(t("chk.problem"))}</th></tr></thead><tbody id="chkBody"></tbody></table></div>
      <div class="hint" style="margin-top:6px">${esc(hint)}</div>`,
    onOpen: (ov) => {
      const body = ov.querySelector("#chkBody");
      let issues = [];
      const draw = () => {
        const withInfo = ov.querySelector("#chkInfo").checked;
        const list = issues.filter((i) => withInfo || i.severity !== "info");
        const n = (s) => issues.filter((i) => i.severity === s).length;
        ov.querySelector("#chkSummary").textContent = t("chk.summary", { e: n("error"), w: n("warning"), i: n("info") });
        body.innerHTML = list.map((i, idx) => `<tr data-i="${idx}" class="chk-${i.severity}"><td>${esc(sevLabel[i.severity])}</td><td>${esc(i.person_name)}</td><td style="word-break:break-all">${esc(message(i))}</td></tr>`).join("")
          || `<tr><td colspan="3" class="hint">${esc(t("chk.none"))}</td></tr>`;
        body._list = list;
      };
      const load = async () => { issues = await call(command, { treeId: state.treeId }); draw(); };
      ov.querySelector("#chkInfo").onchange = draw;
      let picked = null;
      const repairBtn = ov.querySelector("#chkRepair");
      const pick = (tr) => {
        body.querySelectorAll("tr.sel").forEach((r) => r.classList.remove("sel"));
        picked = tr ? body._list[+tr.dataset.i] : null;
        if (tr) tr.classList.add("sel");
        if (repairBtn) repairBtn.disabled = !(picked && repairable.includes(picked.code));
      };
      body.addEventListener("click", (e) => pick(e.target.closest("tr[data-i]")));
      if (repairBtn) repairBtn.onclick = async () => {
        if (!picked || !repairable.includes(picked.code)) return;
        const issue = picked;
        const ok = await askConfirm(t("fck.repairTitle"), t("fck.confirm." + issue.code, Object.fromEntries(issue.args.map((a, n) => ["a" + n, esc(a)]))), t("fck.repairGo"));
        if (!ok) return;
        try {
          const r = await invoke("file_repair", { treeId: state.treeId, personId: issue.person_id, code: issue.code, args: issue.args });
          toast(r);
        } catch (e) { toast(String(e), true); }
        picked = null; await load();
        if (repairBtn) repairBtn.disabled = true;
      };
      body.addEventListener("dblclick", async (e) => {
        const tr = e.target.closest("tr[data-i]"); if (!tr) return;
        const person = await call("get_person", { id: body._list[+tr.dataset.i].person_id });
        if (person) { await personForm(person); await load(); }
      });
      load();
    },
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
  });
}

const treeName = () => state.trees.find((x) => x.id === state.treeId)?.name ?? "";
const consistencyDialog = () => issueListDialog({ title: t("chk.title", { name: treeName() }), command: "consistency_check", prefix: "chk", hint: t("chk.hint") });
const fileCheckDialog = () => issueListDialog({ title: t("fck.title", { name: treeName() }), command: "file_check", prefix: "fck", hint: t("fck.hint"), repairable: ["file_outside_folder", "folder_missing", "folder_name_stale"] });
