// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// The research module in the person window (the "Research" tab: questions, search log, leads; the "Comments" tab) and the windows
// "Leads to check (whole tree)" and "Review and repair list". Depends on base.js (and the following basic files), facts.js (sourceField) and i18n.js.

const todayStr = () => new Date(Date.now() - new Date().getTimezoneOffset() * 60000).toISOString().slice(0, 10);
const Q_STATUSES = ["Open", "Answered", "Abandoned"];
const LOG_OUTCOMES = ["NotFound", "Found", "Partial", "Inconclusive"];
const qStatusLabel = (s) => tv("rs.status." + s) ?? s;
const outcomeLabel = (o) => tv("rs.outcome." + o) ?? o;

// A list with a fixed row height + a details panel underneath + Add/Edit/Delete buttons.
function listPane(host, { cols, load, detail, add, edit, del, delAsk, extras = [] }) {
  host.innerHTML = `<div class="minitable fixedrows" style="max-height:190px"><table><colgroup>${cols.map((c) => `<col style="width:${c.w}%">`).join("")}</colgroup>
      <thead><tr>${cols.map((c) => `<th>${esc(c.label)}</th>`).join("")}</tr></thead><tbody></tbody></table><div class="empty" style="display:none;padding:14px">${esc(t("rs.none"))}</div></div>
    <div class="btnrow" style="margin:8px 0"><button data-a="add" class="primary">${esc(t("rs.add"))}</button><button data-a="edit">${esc(t("btn.edit"))}</button><button data-a="del" class="danger">${esc(t("btn.delTreeShort"))}</button>
      ${extras.map((x, i) => `<button data-x="${i}">${esc(x.label)}</button>`).join("")}</div>
    <div class="tl-detail" style="height:170px;margin-top:0"></div>`;
  const body = host.querySelector("tbody"), empty = host.querySelector(".empty"), box = host.querySelector(".tl-detail");
  let rows = [], sel = null;
  const current = () => rows.find((r) => r.id === sel);
  const draw = () => {
    body.innerHTML = rows.map((r) => `<tr data-id="${r.id}" class="${r.id === sel ? "sel" : ""}">${cols.map((c) => { const v = c.cell(r) ?? ""; return `<td title="${esc(v)}">${esc(v)}</td>`; }).join("")}</tr>`).join("");
    empty.style.display = rows.length ? "none" : "block";
    const c = current();
    host.querySelector("[data-a=edit]").disabled = host.querySelector("[data-a=del]").disabled = !c;
    host.querySelectorAll("[data-x]").forEach((b) => (b.disabled = !c));
    box.innerHTML = c ? esc(detail(c)) : `<span class="hint">${esc(t("rs.pick"))}</span>`;
  };
  const reload = async () => { rows = await load(); if (!current()) sel = rows[0]?.id ?? null; draw(); };
  body.addEventListener("click", (e) => { const tr = e.target.closest("tr[data-id]"); if (tr) { sel = tr.dataset.id; draw(); } });
  body.addEventListener("dblclick", (e) => { if (e.target.closest("tr[data-id]") && current()) edit(current()).then((ok) => ok && reload()); });
  host.querySelector("[data-a=add]").onclick = async () => { if (await add()) await reload(); };
  host.querySelector("[data-a=edit]").onclick = async () => { const c = current(); if (c && (await edit(c))) await reload(); };
  host.querySelector("[data-a=del]").onclick = async () => {
    const c = current(); if (!c) return;
    if (!(await askConfirm(t("rs.delete"), esc(delAsk(c)), t("btn.delTreeShort"), true))) return;
    await del(c); await reload();
  };
  host.querySelectorAll("[data-x]").forEach((b) => (b.onclick = () => { const c = current(); if (c) extras[+b.dataset.x].onClick(c); }));
  return reload();
}

const saved = (r) => !!r && r !== "no";

// ---------- okna edycji ----------
async function questionDialog(q, person) {
  const base = q ?? { id: crypto.randomUUID(), person_id: person.id, question: "", status: "Open", answer: "", created_on: todayStr(), closed_on: "" };
  const r = await openDialog({
    title: t(q ? "rs.q.edit" : "rs.q.new"), wide: true,
    bodyHtml: `<div class="field"><label>${esc(t("rs.q.question"))}</label><textarea data-k="question" style="min-height:70px"></textarea></div>
      <div class="field" style="margin-top:8px"><label>${esc(t("rs.q.status"))}</label><select data-k="status">${Q_STATUSES.map((s) => `<option value="${s}">${esc(qStatusLabel(s))}</option>`).join("")}</select></div>
      <div class="field" style="margin-top:8px"><label>${esc(t("rs.q.answer"))}</label><textarea data-k="answer" style="min-height:110px"></textarea><div class="hint">${esc(t("rs.q.answerHint"))}</div></div>`,
    onOpen: (ov) => { for (const el of ov.querySelectorAll("[data-k]")) el.value = base[el.dataset.k] ?? ""; },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("save"), cls: "primary",
      collect: (ov) => {
        const v = { ...base }; for (const el of ov.querySelectorAll("[data-k]")) v[el.dataset.k] = el.value;
        if (!v.question.trim()) { toast(t("rs.q.need"), true); return undefined; }
        if (v.status === "Answered" && !v.answer.trim()) { toast(t("rs.q.needAnswer"), true); return undefined; }
        v.closed_on = v.status === "Open" ? "" : v.closed_on || todayStr();
        return v;
      },
      action: (v) => call("save_question", { question: v }) }],
  });
  return saved(r);
}

async function logDialog(entry, person, questions) {
  const base = entry ?? { id: crypto.randomUUID(), person_id: person.id, question_id: null, searched_on: todayStr(), searched_where: "", outcome: "NotFound", notes: "", source_id: null };
  let srcName = "";
  if (base.source_id) { try { srcName = ((await invoke("list_sources")).find((x) => x.id === base.source_id) || {}).name || ""; } catch { /* the name is simply not shown */ } }
  const src = sourceField(base.source_id, srcName, person.id);
  const r = await openDialog({
    title: t(entry ? "rs.l.edit" : "rs.l.new"), wide: true,
    bodyHtml: `<div class="grid"><div><label>${esc(t("rs.l.date"))}</label><input data-k="searched_on"></div>
      <div><label>${esc(t("rs.l.outcome"))}</label><select data-k="outcome">${LOG_OUTCOMES.map((o) => `<option value="${o}">${esc(outcomeLabel(o))}</option>`).join("")}</select></div>
      <div class="full"><label>${esc(t("rs.l.where"))}</label><textarea data-k="searched_where" style="min-height:56px"></textarea><div class="hint">${esc(t("rs.l.whereHint"))}</div></div>
      <div class="full"><label>${esc(t("rs.l.question"))}</label><select data-k="question_id"><option value="">${esc(t("rs.l.noQuestion"))}</option>${questions.map((q) => `<option value="${q.id}">${esc(q.question.slice(0, 90))}</option>`).join("")}</select></div>
      <div class="full" id="logSrc"></div>
      <div class="full"><label>${esc(t("rs.l.notes"))}</label><textarea data-k="notes" style="min-height:90px"></textarea></div></div>`,
    onOpen: (ov) => { for (const el of ov.querySelectorAll("[data-k]")) el.value = base[el.dataset.k] ?? ""; ov.querySelector("#logSrc").appendChild(src.el); },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("save"), cls: "primary",
      collect: (ov) => {
        const v = { ...base }; for (const el of ov.querySelectorAll("[data-k]")) v[el.dataset.k] = el.value;
        if (!v.searched_where.trim()) { toast(t("rs.l.need"), true); return undefined; }
        v.question_id = v.question_id || null; v.source_id = src.get();
        return v;
      },
      action: (v) => call("save_log", { entry: v }) }],
  });
  return saved(r);
}

async function leadDialog(lead, person) {
  const base = lead ?? { id: crypto.randomUUID(), person_id: person.id, text: "", url: "" };
  const r = await openDialog({
    title: t(lead ? "rs.t.edit" : "rs.t.new"), wide: true,
    bodyHtml: `<div class="field"><label>${esc(t("rs.t.text"))}</label><textarea data-k="text" style="min-height:100px"></textarea></div>
      <div class="field" style="margin-top:8px"><label>${esc(t("rs.t.url"))}</label><input data-k="url" placeholder="https://"></div>`,
    onOpen: (ov) => { for (const el of ov.querySelectorAll("[data-k]")) el.value = base[el.dataset.k] ?? ""; },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("save"), cls: "primary",
      collect: (ov) => {
        const v = { ...base }; for (const el of ov.querySelectorAll("[data-k]")) v[el.dataset.k] = el.value.trim();
        if (!v.text && !v.url) { toast(t("rs.t.need"), true); return undefined; }
        if (v.url && !/^https?:\/\//i.test(v.url)) v.url = "https://" + v.url;
        return v;
      },
      action: (v) => call("save_lead", { lead: v }) }],
  });
  return saved(r);
}

const openLink = (url) => { if (url) invoke("open_url", { url }).catch((e) => toast(String(e), true)); };

async function commentDialog(c, person) {
  const base = c ?? { id: crypto.randomUUID(), person_id: person.id, text: "", author: "", created_on: "", updated_on: "", origin: "", external_id: "", external_status: "", external_version: null, remark: "" };
  let lastAuthor = ""; try { lastAuthor = localStorage.getItem("genea.author") || ""; } catch { /* ignoruj */ }
  const r = await openDialog({
    title: t(c ? "rs.c.edit" : "rs.c.new"), wide: true,
    bodyHtml: `<div class="field"><label>${esc(t("rs.c.author"))}</label><input data-k="author"></div>
      <div class="field" style="margin-top:8px"><label>${esc(t("rs.c.text"))}</label><textarea data-k="text" style="min-height:140px"></textarea></div>
      ${base.origin ? `<div class="hint" style="margin-top:6px">${esc(t("rs.c.external", { origin: base.origin }))}</div>` : ""}`,
    onOpen: (ov) => { for (const el of ov.querySelectorAll("[data-k]")) el.value = base[el.dataset.k] || (el.dataset.k === "author" ? lastAuthor : ""); },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("save"), cls: "primary",
      collect: (ov) => {
        const v = { ...base }; for (const el of ov.querySelectorAll("[data-k]")) v[el.dataset.k] = el.value;
        if (!v.text.trim()) { toast(t("rs.c.need"), true); return undefined; }
        try { localStorage.setItem("genea.author", v.author); } catch { /* ignoruj */ }
        return v;
      },
      action: (v) => call("save_comment", { comment: v }) }],
  });
  return saved(r);
}

// ---------- the "Research" tab ----------
function researchPane(ov, person) {
  const pane = ov.querySelector('[data-pane="research"]');
  pane.innerHTML = `<div class="tabs" style="padding:0;margin-bottom:10px"><button class="tab on" data-sub="q">${esc(t("rs.questions"))}</button><button class="tab" data-sub="log">${esc(t("rs.log"))}</button><button class="tab" data-sub="leads">${esc(t("rs.leads"))}</button></div>
    <div data-sp="q"></div><div data-sp="log" style="display:none"></div><div data-sp="leads" style="display:none"></div>`;
  let questions = [];
  const qText = (id) => questions.find((x) => x.id === id)?.question ?? "";
  const panes = {
    q: () => listPane(pane.querySelector('[data-sp="q"]'), {
      cols: [{ label: t("rs.q.status"), w: 16, cell: (r) => qStatusLabel(r.status) }, { label: t("rs.q.question"), w: 46, cell: (r) => r.question }, { label: t("rs.q.answer"), w: 38, cell: (r) => r.answer }],
      load: async () => (questions = await call("list_questions", { personId: person.id })),
      detail: (r) => `${r.question}\n\n${qStatusLabel(r.status)}${r.created_on ? `  ·  ${r.created_on}` : ""}${r.closed_on ? ` → ${r.closed_on}` : ""}${r.answer ? `\n\n${t("rs.q.answer")}:\n${r.answer}` : ""}`,
      add: () => questionDialog(null, person), edit: (r) => questionDialog(r, person),
      del: (r) => call("delete_question", { id: r.id }), delAsk: (r) => t("rs.q.deleteAsk", { q: r.question.slice(0, 80) }),
    }),
    log: async () => {
      questions = await call("list_questions", { personId: person.id });
      return listPane(pane.querySelector('[data-sp="log"]'), {
        cols: [{ label: t("rs.l.date"), w: 13, cell: (r) => r.searched_on }, { label: t("rs.l.where"), w: 47, cell: (r) => r.searched_where }, { label: t("rs.l.outcome"), w: 14, cell: (r) => outcomeLabel(r.outcome) }, { label: t("rs.l.question"), w: 26, cell: (r) => qText(r.question_id) }],
        load: () => call("list_log", { personId: person.id }),
        detail: (r) => `${r.searched_on}  ·  ${outcomeLabel(r.outcome)}\n\n${r.searched_where}${qText(r.question_id) ? `\n\n${t("rs.l.question")}: ${qText(r.question_id)}` : ""}${r.notes ? `\n\n${r.notes}` : ""}`,
        add: () => logDialog(null, person, questions), edit: (r) => logDialog(r, person, questions),
        del: (r) => call("delete_log", { id: r.id }), delAsk: (r) => t("rs.l.deleteAsk", { w: r.searched_where.slice(0, 80) }),
      });
    },
    leads: () => listPane(pane.querySelector('[data-sp="leads"]'), {
      cols: [{ label: t("rs.t.text"), w: 68, cell: (r) => r.text }, { label: t("rs.t.url"), w: 32, cell: (r) => r.url }],
      load: () => call("list_leads", { personId: person.id }),
      detail: (r) => `${r.text}${r.url ? `\n\n${r.url}` : ""}`,
      add: () => leadDialog(null, person), edit: (r) => leadDialog(r, person),
      del: (r) => call("delete_lead", { id: r.id }), delAsk: (r) => t("rs.t.deleteAsk", { t: (r.text || r.url).slice(0, 80) }),
      extras: [{ label: t("rs.t.open"), onClick: (r) => openLink(r.url) }],
    }),
  };
  const done = new Set();
  const show = (name) => {
    pane.querySelectorAll("[data-sub]").forEach((b) => b.classList.toggle("on", b.dataset.sub === name));
    pane.querySelectorAll("[data-sp]").forEach((p) => (p.style.display = p.dataset.sp === name ? "" : "none"));
    if (!done.has(name)) { done.add(name); panes[name](); }
  };
  pane.querySelectorAll("[data-sub]").forEach((b) => (b.onclick = () => show(b.dataset.sub)));
  show("q");
}

// ---------- the "Comments" tab ----------
function commentsPane(ov, person) {
  const host = ov.querySelector('[data-pane="comments"]');
  return listPane(host, {
    cols: [{ label: t("rs.c.author"), w: 20, cell: (r) => r.author }, { label: t("fact.date"), w: 14, cell: (r) => r.updated_on || r.created_on }, { label: t("rs.c.text"), w: 66, cell: (r) => r.text }],
    load: () => call("list_comments", { personId: person.id }),
    detail: (r) => `${r.author}${r.origin ? `  ·  ${r.origin}${r.external_status ? ` (${r.external_status})` : ""}` : ""}  ·  ${r.updated_on || r.created_on}\n\n${r.text}${r.remark ? `\n\n— ${r.remark}` : ""}`,
    add: () => commentDialog(null, person), edit: (r) => commentDialog(r, person),
    del: (r) => call("delete_comment", { id: r.id }), delAsk: (r) => t("rs.c.deleteAsk", { a: r.author || "—" }),
  });
}

// ---------- leads: the whole tree ----------
async function treeLeadsDialog() {
  if (!state.treeId) { toast(t("def.none"), true); return; }
  await openDialog({
    title: t("rs.tree.title", { name: treeName() }), wide: true, fixed: true,
    bodyHtml: `<div class="btnrow" style="margin-bottom:8px"><input id="tlQ" placeholder="${esc(t("rs.tree.filter"))}" style="max-width:300px"><span class="spacer"></span><span id="tlCount" class="hint"></span></div>
      <div class="minitable fixedrows" style="max-height:none"><table><colgroup><col style="width:24%"><col style="width:50%"><col style="width:26%"></colgroup><thead><tr><th>${esc(t("chk.person"))}</th><th>${esc(t("rs.t.text"))}</th><th>${esc(t("rs.t.url"))}</th></tr></thead><tbody id="tlBody"></tbody></table></div>
      <div class="hint" style="margin-top:6px">${esc(t("rs.tree.hint"))}</div>`,
    onOpen: (ov) => {
      const body = ov.querySelector("#tlBody"), q = ov.querySelector("#tlQ");
      let rows = [], shown = [];
      const draw = () => {
        const term = q.value.trim().toLowerCase();
        shown = rows.filter((r) => !term || [r.person_name, r.text, r.url].some((v) => (v || "").toLowerCase().includes(term)));
        ov.querySelector("#tlCount").textContent = t("rs.tree.count", { n: shown.length });
        body.innerHTML = shown.map((r, i) => `<tr data-i="${i}"><td title="${esc(r.person_name)}">${esc(r.person_name)}</td><td title="${esc(r.text)}">${esc(r.text)}</td><td title="${esc(r.url)}">${r.url ? `<a href="#" data-link="${i}">${esc(r.url)}</a>` : ""}</td></tr>`).join("");
      };
      q.oninput = draw;
      body.addEventListener("click", (e) => { const a = e.target.closest("[data-link]"); if (a) { e.preventDefault(); openLink(shown[+a.dataset.link].url); } });
      body.addEventListener("dblclick", async (e) => {
        const tr = e.target.closest("tr[data-i]"); if (!tr || e.target.closest("[data-link]")) return;
        const p = await call("get_person", { id: shown[+tr.dataset.i].person_id });
        if (p) { await personForm(p); rows = await call("list_tree_leads", { treeId: state.treeId }); draw(); }
      });
      call("list_tree_leads", { treeId: state.treeId }).then((r) => { rows = r; draw(); });
    },
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
  });
}

// ---------- lista do przejrzenia i naprawy ----------
const REVIEW_STATUSES = ["Open", "Done", "Ignored"];
const reviewStatusLabel = (s) => tv("rs.rv.status." + s) ?? s;
function reviewText(item) {
  if (item.kind !== "check") return item.description;
  const [code, ...args] = item.description.split("|");
  return t("chk." + code, Object.fromEntries(args.map((a, n) => ["a" + n, a])));
}

async function reviewDialog() {
  if (!state.treeId) { toast(t("def.none"), true); return; }
  await openDialog({
    title: t("rs.rv.title", { name: treeName() }), wide: true, fixed: true,
    bodyHtml: `<div class="btnrow" style="margin-bottom:8px"><select id="rvFilter" style="width:auto"><option value="Open">${esc(reviewStatusLabel("Open"))}</option><option value="Done">${esc(reviewStatusLabel("Done"))}</option><option value="Ignored">${esc(reviewStatusLabel("Ignored"))}</option><option value="">${esc(t("rs.rv.all"))}</option></select>
        <button type="button" id="rvSeed">${esc(t("rs.rv.seed"))}</button><span class="spacer"></span><span id="rvCount" class="hint"></span></div>
      <div class="minitable fixedrows" style="max-height:300px"><table><colgroup><col style="width:5%"><col style="width:14%"><col style="width:24%"><col style="width:57%"></colgroup><thead><tr><th></th><th>${esc(t("chk.severity"))}</th><th>${esc(t("chk.person"))}</th><th>${esc(t("chk.problem"))}</th></tr></thead><tbody id="rvBody"></tbody></table></div>
      <div class="btnrow" style="margin:8px 0"><button type="button" data-set="Done">${esc(t("rs.rv.markDone"))}</button><button type="button" data-set="Ignored">${esc(t("rs.rv.markIgnored"))}</button><button type="button" data-set="Open">${esc(t("rs.rv.reopen"))}</button>
        <button type="button" id="rvNote">${esc(t("rs.rv.note"))}</button><button type="button" id="rvDel" class="danger">${esc(t("btn.delTreeShort"))}</button></div>
      <div class="tl-detail" id="rvDetail" style="height:120px;margin-top:0"></div>`,
    onOpen: (ov) => {
      const body = ov.querySelector("#rvBody"), filter = ov.querySelector("#rvFilter"), detail = ov.querySelector("#rvDetail");
      let rows = [], shown = [], sel = null; const checked = new Set();
      const draw = () => {
        shown = rows.filter((r) => !filter.value || r.status === filter.value);
        ov.querySelector("#rvCount").textContent = t("rs.rv.count", { n: shown.length, all: rows.length });
        body.innerHTML = shown.map((r) => `<tr data-id="${r.id}" class="${r.id === sel ? "sel" : ""}"><td><input type="checkbox" data-c="${r.id}" ${checked.has(r.id) ? "checked" : ""} style="width:auto"></td><td>${esc(reviewStatusLabel(r.status))}</td><td title="${esc(r.person_name)}">${esc(r.person_name)}</td><td title="${esc(reviewText(r))}">${esc(reviewText(r))}</td></tr>`).join("")
          || `<tr><td colspan="4" class="hint">${esc(t("rs.rv.none"))}</td></tr>`;
        const c = rows.find((r) => r.id === sel);
        detail.textContent = c ? `${reviewText(c)}\n\n${c.origin || ""}${c.created_on ? `  ·  ${c.created_on}` : ""}${c.resolved_on ? ` → ${c.resolved_on}` : ""}${c.notes ? `\n\n${t("rs.rv.note")}: ${c.notes}` : ""}` : t("rs.pick");
      };
      const load = async () => { rows = await call("list_review", { treeId: state.treeId }); draw(); };
      const targets = () => (checked.size ? rows.filter((r) => checked.has(r.id)) : rows.filter((r) => r.id === sel));
      filter.onchange = draw;
      body.addEventListener("click", (e) => {
        const cb = e.target.closest("[data-c]");
        if (cb) { cb.checked ? checked.add(cb.dataset.c) : checked.delete(cb.dataset.c); return; }
        const tr = e.target.closest("tr[data-id]"); if (tr) { sel = tr.dataset.id; draw(); }
      });
      body.addEventListener("dblclick", async (e) => {
        const tr = e.target.closest("tr[data-id]"); if (!tr || e.target.closest("[data-c]")) return;
        const p = await call("get_person", { id: rows.find((r) => r.id === tr.dataset.id).person_id });
        if (p) { await personForm(p); await load(); }
      });
      ov.querySelector("#rvSeed").onclick = async () => { const n = await call("seed_review", { treeId: state.treeId }); toast(t("rs.rv.seeded", { n })); await load(); };
      ov.querySelectorAll("[data-set]").forEach((b) => (b.onclick = async () => {
        const list = targets(); if (!list.length) { toast(t("rs.rv.selectFirst"), true); return; }
        for (const r of list) { const { person_name, ...item } = r; await call("save_review", { item: { ...item, status: b.dataset.set, resolved_on: b.dataset.set === "Open" ? "" : "" } }); }
        checked.clear(); await load();
      }));
      ov.querySelector("#rvNote").onclick = async () => {
        const c = rows.find((r) => r.id === sel); if (!c) { toast(t("rs.rv.selectFirst"), true); return; }
        const res = await openDialog({ title: t("rs.rv.note"), bodyHtml: `<textarea id="rvNoteText" style="min-height:120px"></textarea>`, onOpen: (d) => (d.querySelector("#rvNoteText").value = c.notes || ""),
          buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("save"), cls: "primary", collect: (d) => d.querySelector("#rvNoteText").value }] });
        if (res !== null && res !== "no") { const { person_name, ...item } = c; await call("save_review", { item: { ...item, notes: res } }); await load(); }
      };
      ov.querySelector("#rvDel").onclick = async () => {
        const list = targets(); if (!list.length) { toast(t("rs.rv.selectFirst"), true); return; }
        if (!(await askConfirm(t("rs.delete"), esc(t("rs.rv.deleteAsk", { n: list.length })), t("btn.delTreeShort"), true))) return;
        for (const r of list) await call("delete_review", { id: r.id });
        checked.clear(); sel = null; await load();
      };
      load();
    },
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
  });
}

// Manually adding a person to the review list (from the people list context menu).
async function addToReviewDialog(person) {
  if (!person) { toast(t("cov.selectPerson"), true); return; }
  const res = await openDialog({
    title: t("rs.rv.addTitle", { name: `${person.last_name} ${person.first_name}`.trim() }),
    bodyHtml: `<div class="field"><label>${esc(t("rs.rv.addText"))}</label><textarea id="rvAddText" style="min-height:110px"></textarea></div>`,
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("save"), cls: "primary",
      collect: (d) => { const v = d.querySelector("#rvAddText").value.trim(); if (!v) { toast(t("rs.rv.addNeed"), true); return undefined; } return v; } }],
  });
  if (res === null || res === "no") return;
  await call("save_review", { item: { id: crypto.randomUUID(), person_id: person.id, kind: "manual", description: res, status: "Open", origin: "ręcznie" /* i18n-ignore: stored value */, notes: "", created_on: "", resolved_on: "" } });
  toast(t("rs.rv.added"));
}
