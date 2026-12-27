// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Nosse Foto - UI. Scripts are loaded one after another in a single global scope (see index.html); the order matters.
// Saving, batch processing, the queue, the photo description (metadata).

// ---------- saving and batch processing ----------
const saveOptions = () => ({ dest_dir: app.destDir, add_suffix: app.prefs.addSuffix, also_jpeg: app.prefs.alsoJpeg, jpeg_quality: app.prefs.jpegQuality, tiff_lzw: app.prefs.tiffLzw });
const norm = (p) => String(p).replace(/[\\/]+$/, "").replace(/\//g, "\\").toLowerCase();
async function ensureDest() {
  if (!app.destDir) { const d = await pickDir("dir.dest"); if (!d) return false; app.destDir = d; $("destDir").value = d; savePrefs(); }
  return true;
}
async function warnOverwrite() {
  if (app.prefs.addSuffix || norm(app.destDir) !== norm(app.srcDir)) return true;
  return askConfirm(t("save.overwriteTitle"), esc(t("save.overwriteAsk")), t("save.overwriteGo"), true);
}
$("btnSave").onclick = async () => {
  if (!app.cur) { toast(t("save.noFile"), true); return; }
  if (!(await ensureDest()) || !(await warnOverwrite())) return;
  setBusy(true); $("status").textContent = t("save.working");
  try {
    const copy = app.link?.ok && $("optTreeCopy").checked;
    const tree = copy ? { tree_id: app.treeId, person_ids: [...app.chosen.keys()], copy_what: $("optTreeWhat").value, kind: $("optTreeKind").value } : null;
    const r = await invoke("save_current", { settings: app.S, brush: app.brush, options: saveOptions(), tree });
    app.saved.add(app.cur.path); renderFiles();
    if (r.tree?.conflicts?.length) await resolveConflicts(r.tree, tree);
    const treeNote = r.tree ? " " + t("tr.saved", { c: r.tree.copied, a: r.tree.already, m: r.tree.marks }) + (r.tree.failed.length ? " " + t("tr.failed", { n: r.tree.failed.length }) : "") : "";
    toast(t("save.done", { n: r.files.length, list: r.files.map((f) => f.split(/[\\/]/).pop()).join(", ") }) + treeNote, !!r.tree?.failed.length);
    $("status").textContent = t("save.done", { n: r.files.length, list: r.files[0] });
  } catch (e) { toast(String(e), true); } finally { setBusy(false); }
};
// A file with the same name but different content at a person's: we ask ONCE for all such people (overwrite / keep both / skip).
async function resolveConflicts(rep, tree) {
  const list = rep.conflicts.map((c) => `<li>${esc(c.label)}</li>`).join("");
  const name = rep.file.split(/[\\/]/).pop();
  const policy = await openDialog({
    title: t("cf.title"), noClose: true,
    bodyHtml: `<p>${t("cf.ask", { name: esc(name) })}</p><ul class="cflist">${list}</ul><p class="hint">${esc(t("cf.hint"))}</p>`,
    buttons: [{ id: "overwrite", label: t("cf.overwrite"), cls: "primary" }, { id: "keep", label: t("cf.keep") }, { id: "skip", label: t("cf.skip") }],
  });
  try {
    const r = await invoke("resolve_conflicts", { file: rep.file, personIds: rep.conflicts.map((c) => c.person_id), treeId: tree.tree_id, kind: tree.kind, tags: rep.tags, policy });
    rep.copied += r.copied; rep.already += r.already; rep.failed.push(...r.failed);
  } catch (e) { toast(String(e), true); }
}

// A shared progress window for "whole directory" and "queue": `start` launches the work in the background, and the batch-progress/batch-done events drive the window.
async function runWithProgress(titleKey, start) {
  const ev = window.__TAURI__.event;
  const unlisten = [];
  let finish;
  const done = new Promise((r) => (finish = r));
  const dlg = openDialog({
    title: t(titleKey), noClose: true,
    bodyHtml: `<div class="progress"><div id="bBar"></div></div><p id="bText" class="hint">…</p><p id="bErr" class="hint" style="color:var(--danger)"></p>`,
    buttons: [{ id: "cancel", label: t("cancel"), keepOpen: true, action: () => invoke("batch_cancel") }],
    onOpen: (ov) => {
      let errs = 0;
      ev.listen("batch-progress", (e) => {
        const p = e.payload; ov.querySelector("#bBar").style.width = (100 * p.index / p.total) + "%";
        ov.querySelector("#bText").textContent = t("batch.progress", { i: p.index, n: p.total, name: p.path.split(/[\\/]/).pop() });
        if (p.ok) app.saved.add(p.path); else { errs++; ov.querySelector("#bErr").textContent = t("batch.errors", { n: errs }) + " " + p.message; }
      }).then((u) => unlisten.push(u));
      ev.listen("batch-done", (e) => { ov.__close(e.payload); finish(e.payload); }).then((u) => unlisten.push(u));
    },
  });
  try { await start(); } catch (e) { toast(String(e), true); dialogStack.slice().forEach((o) => o.__close?.(null)); finish({ total: 0, failed: 0, cancelled: true }); }
  const r = await done; await dlg; unlisten.forEach((u) => u()); renderFiles();
  toast(t(r.cancelled ? "batch.cancelled" : "batch.finished", { n: r.total, failed: r.failed }), r.failed > 0);
  return r;
}
$("btnBatch").onclick = async () => {
  if (!app.files.length) { toast(t("save.noFiles"), true); return; }
  if (isNeutral(app.S)) { toast(t("save.neutral"), true); return; }
  if (!(await ensureDest()) || !(await warnOverwrite())) return;
  const rotNote = app.rotation ? " " + t("batch.rotation", { deg: app.rotation }) : "";
  if (!(await askConfirm(t("batch.title"), esc(t("batch.ask", { n: app.files.length, dir: app.destDir })) + esc(rotNote), t("batch.go")))) return;
  const jobs = app.files.map((f) => ({ path: f.path, settings: app.S, rotation: app.rotation }));
  await runWithProgress("batch.title", () => invoke("batch_start", { jobs, options: saveOptions() }));
};

// ---------- the queue (each photo's settings separately, processed together) ----------
app.queue = []; app.queuedPaths = new Set(); let restoring = false, qSyncTimer = null;
// Windows and macOS ignore letter case in paths; on Linux A.jpg and a.jpg are two photos (like path_key in nosse-core).
const ignoreCase = /Windows|Macintosh/.test(navigator.userAgent);
const samePath = (a, b) => (ignoreCase ? String(a).toLowerCase() === String(b).toLowerCase() : String(a) === String(b));
const inQueue = (path) => app.queue.some((q) => samePath(q.source_file, path));
async function loadQueue() { app.queue = await invoke("queue_list").catch(() => []); renderQueue(); refreshQueueButton(); }
function refreshQueueButton() { $("btnQueue").textContent = app.cur && inQueue(app.cur.path) ? t("q.update") : t("q.add"); }
function describeQ(q) {
  const p = [];
  if (q.settings.name && q.settings.name !== "Własne") p.push(q.settings.name); // i18n-ignore: stored default preset name
  if (q.rotation) p.push(t("q.rot", { deg: q.rotation }));
  if (Math.abs(q.angle) >= 0.05) p.push(t("q.straight", { deg: q.angle.toFixed(1) }));
  if (q.crop) p.push(t("q.crop"));
  if (q.people.length) p.push(t("q.people", { n: q.people.length }));
  return p.length ? p.join(", ") : t("q.custom");
}
function renderQueue() {
  $("qBody").innerHTML = app.queue.length
    ? app.queue.map((q) => `<tr data-p="${esc(q.source_file)}"><td style="width:26px"><input type="checkbox"></td><td><b>${esc(q.source_file.split(/[\\/]/).pop())}</b><div class="hint">${esc(describeQ(q))}</div>${q.missing ? `<div class="hint"><b>${esc(t("q.missing"))}</b></div>` : ""}</td></tr>`).join("")
    : `<tr><td class="hint">${esc(t("q.empty"))}</td></tr>`;
  $("qInfo").textContent = app.queue.length ? t("q.count", { n: app.queue.length }) : "";
}
async function buildQueueItem() {
  const ops = await invoke("applied_source_ops");
  const meta = await invoke("get_meta_edit").catch(() => null);
  return {
    source_file: app.cur.path, settings: { ...app.S }, rotation: app.rotation, angle: ops[0], crop: ops[1] ?? null,
    people: [...app.chosen.values()].map((p) => ({ id: p.id, tag: p.tag })), keep_tags: !app.peopleTouched, meta,
    copy_to_tree: !!(app.link?.ok && $("optTreeCopy").checked), tree_id: app.treeId, copy_what: $("optTreeWhat").value, kind: $("optTreeKind").value,
  };
}
async function queueAdd(silent) {
  if (!app.cur) { toast(t("save.noFile"), true); return; }
  try { await invoke("queue_put", { item: await buildQueueItem() }); }
  catch (e) {
    if (e.code === "queue.brush") {
      if (silent) return;
      if (await askConfirm(t("q.brushTitle"), esc(t("q.brushAsk")), t("q.brushGo"))) $("btnSave").click();
    } else toast(String(e), true);
    return;
  }
  await loadQueue();
  if (!silent) toast(t("q.added", { name: app.cur.name }));
}
$("btnQueue").onclick = () => queueAdd(false);
// every change to the settings of a photo in the queue updates the entry (otherwise the batch would silently produce the old version)
function syncQueueEntry() {
  if (restoring || !app.cur || !inQueue(app.cur.path)) return;
  clearTimeout(qSyncTimer); qSyncTimer = setTimeout(() => queueAdd(true), 600);
}
async function restoreFromQueue(q) {
  restoring = true;
  try {
    app.S = { ...DEFAULT_S, ...q.settings }; syncControls(); drawPresets(app.presets.some((p) => p.name === q.settings.name) ? q.settings.name : "");
    skipStraightenOnce = true; // the straightening decision was made and is remembered
    let size = null;
    if (q.angle) size = await invoke("apply_straighten", { angle: q.angle });
    if (q.crop) size = await invoke("apply_crop", { crop: q.crop });
    if (size) await sourceChanged(size);
    if (q.rotation) await rotate(q.rotation);
    app.chosen.clear(); for (const p of q.people) app.chosen.set(p.id, { id: p.id, tag: p.tag, label: p.tag });
    if (!q.keep_tags) pushTags(); if (app.link?.ok) renderPeople();
    if (q.meta) await invoke("set_photo_meta", { meta: q.meta });
    stApplied = !!q.angle; hideStraightenBar();
  } finally { restoring = false; }
  toast(t("q.restored"));
}
$("qBody").addEventListener("dblclick", (e) => { const tr = e.target.closest("tr[data-p]"); if (tr) openFile(app.files.find((f) => samePath(f.path, tr.dataset.p)) ?? { path: tr.dataset.p, name: tr.dataset.p.split(/[\\/]/).pop() }); });
$("btnQRemove").onclick = async () => {
  const paths = [...document.querySelectorAll("#qBody tr[data-p]")].filter((tr) => tr.querySelector("input").checked).map((tr) => tr.dataset.p);
  if (!paths.length) { toast(t("q.none"), true); return; }
  await invoke("queue_remove", { paths }); await loadQueue();
};
$("btnQRun").onclick = async () => {
  if (!app.queue.length) { toast(t("q.empty"), true); return; }
  if (!(await ensureDest()) || !(await warnOverwrite())) return;
  if (!(await askConfirm(t("q.title"), esc(t("q.ask", { n: app.queue.length, dir: app.destDir })), t("batch.go")))) return;
  await runWithProgress("q.title", () => invoke("queue_run", { options: saveOptions() }));
  await loadQueue();
};
// ---------- the photo description (EXIF metadata written to the result) ----------
const META_FIELDS = [["title", "meta.title"], ["description", "meta.description"], ["keywords", "meta.keywords"], ["place", "meta.place"], ["author", "meta.author"], ["date_text", "meta.date"], ["comment", "meta.comment"]];
app.lastMeta = null;
async function metaDialog() {
  if (!app.cur) { toast(t("save.noFile"), true); return; }
  let m = await invoke("get_photo_meta").catch(() => ({}));
  const empty = META_FIELDS.every(([k]) => !m[k]);
  if (empty && app.prefs.metaCarry && app.lastMeta) m = { ...app.lastMeta };
  const r = await askMeta(m);
  if (!r) return;
  await invoke("set_photo_meta", { meta: r }); app.lastMeta = r; savePrefs(); syncQueueEntry();
  toast(t("meta.saved"));
}
// The photo description form (also for scanning): returns the fields or null.
async function askMeta(m) {
  const body = `<div class="grid">${META_FIELDS.map(([k, lb]) => `<div class="${k === "comment" ? "full" : ""}"><label>${esc(t(lb))}</label>${k === "comment" ? `<textarea data-k="${k}" rows="3"></textarea>` : `<input data-k="${k}">`}</div>`).join("")}
    <div class="full"><label class="chk"><input type="checkbox" id="metaCarry"> <span>${esc(t("meta.carry"))}</span></label></div></div><p class="hint">${esc(t("meta.hint"))}</p>`;
  const r = await openDialog({
    title: t("meta.title.dlg"), wide: true, bodyHtml: body,
    onOpen: (ov) => { META_FIELDS.forEach(([k]) => (ov.querySelector(`[data-k="${k}"]`).value = m[k] ?? "")); ov.querySelector("#metaCarry").checked = app.prefs.metaCarry; },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: "OK", cls: "primary", collect: (ov) => {
      const v = {}; META_FIELDS.forEach(([k]) => (v[k] = ov.querySelector(`[data-k="${k}"]`).value.trim())); v.carry = ov.querySelector("#metaCarry").checked; return v; } }],
  });
  if (!r || r === "no") return null;
  app.prefs.metaCarry = r.carry; delete r.carry;
  return r;
}
$("btnMeta").onclick = metaDialog;
