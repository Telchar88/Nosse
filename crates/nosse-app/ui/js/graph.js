// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// The graphical tree (read-only): DESCENDANTS (a person + spouses in separate boxes, children under the couple) or ANCESTORS
// (a pedigree: father and mother above the child). The layout is computed here (measuring subtree widths, then placing), drawing is SVG,
// so it prints as a vector ("Print / save as PDF") and saves to an .svg file. A double click on a box opens the person.

// sg = the gap between spouses (fits the wedding date above the line), gx = the gap between siblings/branches.
const GBOX = { w: 156, h: 54, gx: 16, sg: 84, gy: 64 };

function graphIndex(persons, rels) {
  const byId = new Map(persons.map((p) => [p.id, p]));
  const kids = new Map(), parents = new Map(), spouses = new Map(), marriage = new Map();
  const push = (m, k, v) => { if (!m.has(k)) m.set(k, []); m.get(k).push(v); };
  for (const r of rels) {
    if (!byId.has(r.person1) || !byId.has(r.person2)) continue;
    if (r.kind === "ParentChild") {
      push(kids, r.person1, r.person2);
      const e = parents.get(r.person2) ?? {};
      if (byId.get(r.person1).gender === "Female") e.mother ??= r.person1; else e.father ??= r.person1;
      parents.set(r.person2, e);
    } else if (r.kind === "Spouse") {
      push(spouses, r.person1, r.person2); push(spouses, r.person2, r.person1);
      marriage.set([r.person1, r.person2].sort().join("|"), r.date || "");
    }
  }
  const key = (a, b) => [a, b].sort().join("|");
  // spouses by wedding date (no date at the end)
  for (const [p, list] of spouses) list.sort((a, b) => DateEntry.sortKey(marriage.get(key(p, a)) || "") - DateEntry.sortKey(marriage.get(key(p, b)) || ""));
  for (const [p, list] of kids) list.sort((a, b) => birthKey(byId.get(a)) - birthKey(byId.get(b)));
  return { byId, kids, parents, spouses, marriage: (a, b) => marriage.get(key(a, b)) || "" };
}

const years = (p) => { const b = (DateEntry.dateParts(p.birth_date).year || p.birth_year || ""), d = DateEntry.dateParts(p.death_date).year || ""; return b || d ? `${b || "?"}–${d}` : ""; };

// ---------- POTOMKOWIE ----------
function layoutDescendants(ix, rootId, maxDepth) {
  const seen = new Set();
  const { w: BW, gx: GX, sg: SG } = GBOX;
  const build = (pid, depth) => {
    if (seen.has(pid)) return { pid, dup: true, width: BW, groups: [], spouses: [] };
    seen.add(pid);
    const sp = ix.spouses.get(pid) ?? [];
    const groups = new Map();
    for (const c of ix.kids.get(pid) ?? []) {
      const par = ix.parents.get(c) ?? {};
      const other = par.father === pid ? par.mother : par.father;
      const k = other && sp.includes(other) ? other : "";
      if (!groups.has(k)) groups.set(k, []);
      groups.get(k).push(c);
    }
    const order = [...sp.filter((s) => groups.has(s)), ...(groups.has("") ? [""] : [])];
    const gl = depth >= maxDepth ? [] : order.map((k) => ({ spouse: k, kids: groups.get(k).map((c) => build(c, depth + 1)) }));
    const headW = BW * (1 + sp.length) + SG * sp.length;
    const allKids = gl.flatMap((g) => g.kids);
    const kidsW = allKids.reduce((a, k) => a + k.width, 0) + GX * Math.max(0, allKids.length - 1);
    return { pid, spouses: sp, groups: gl, headW, kidsW, width: Math.max(headW, kidsW) };
  };
  const root = build(rootId, 0);
  const boxes = [], lines = [], marriages = [];
  const { h: BH, gy: GY } = GBOX;
  const place = (n, x0, depth) => {
    const y = depth * (BH + GY);
    if (n.dup) { boxes.push({ id: n.pid, x: x0 + (n.width - BW) / 2, y, dup: true }); return; }
    const hx = x0 + (n.width - n.headW) / 2;
    boxes.push({ id: n.pid, x: hx, y, root: depth === 0 });
    const centers = { [n.pid]: hx + BW / 2 };
    n.spouses.forEach((s, i) => {
      const sx = hx + (i + 1) * (BW + SG);
      boxes.push({ id: s, x: sx, y, spouse: true });
      centers[s] = sx + BW / 2;
      marriages.push({ x1: hx + i * (BW + SG) + BW, x2: sx, y: y + BH / 2, text: ix.marriage(n.pid, s) });
    });
    let kx = x0 + (n.width - n.kidsW) / 2;
    n.groups.forEach((g, gi) => {
      const pairX = g.spouse ? (centers[n.pid] + centers[g.spouse]) / 2 : centers[n.pid];
      const busY = y + BH + 14 + (gi % 3) * 6;
      const cx = [];
      for (const k of g.kids) { place(k, kx, depth + 1); cx.push(kx + k.width / 2); kx += k.width + GX; }
      const fromY = g.spouse ? y + BH / 2 : y + BH;
      lines.push(`M${pairX},${fromY} V${busY} M${Math.min(pairX, ...cx)},${busY} H${Math.max(pairX, ...cx)}`);
      cx.forEach((c) => lines.push(`M${c},${busY} V${y + BH + GY}`));
    });
  };
  place(root, 0, 0);
  return { boxes, lines, marriages };
}

// ---------- PRZODKOWIE ----------
function layoutAncestors(ix, rootId, gens) {
  const { w: BW, gx: GX, sg: SG, h: BH, gy: GY } = GBOX;
  const seen = new Set();
  const build = (pid, g) => {
    if (seen.has(pid)) return { pid, dup: true, width: BW };
    seen.add(pid);
    const par = ix.parents.get(pid) ?? {};
    const f = g < gens && par.father ? build(par.father, g + 1) : null;
    const m = g < gens && par.mother ? build(par.mother, g + 1) : null;
    const parentsW = (f ? f.width : 0) + (m ? m.width : 0) + (f && m ? SG : 0);
    return { pid, f, m, width: Math.max(BW, parentsW), parentsW };
  };
  const root = build(rootId, 0);
  const depthOf = (n) => (n ? 1 + Math.max(depthOf(n.f), depthOf(n.m)) : 0);
  const rows = depthOf(root);
  const boxes = [], lines = [], marriages = [];
  const place = (n, x0, g) => {
    const y = (rows - 1 - g) * (BH + GY);
    const cx = x0 + n.width / 2;
    boxes.push({ id: n.pid, x: cx - BW / 2, y, root: g === 0, dup: n.dup });
    if (n.dup || (!n.f && !n.m)) return cx;
    let px = x0 + (n.width - n.parentsW) / 2;
    const centers = [];
    for (const p of [n.f, n.m]) { if (!p) continue; centers.push(place(p, px, g + 1)); px += p.width + SG; }
    const busY = y - GY / 2;
    lines.push(`M${cx},${y} V${busY} M${Math.min(...centers)},${busY} H${Math.max(...centers)}`);
    centers.forEach((c) => lines.push(`M${c},${busY} V${y - GY}`));
    if (n.f && n.m) marriages.push({ x1: centers[0] + BW / 2, x2: centers[1] - BW / 2, y: y - GY - BH / 2, text: ix.marriage(n.f.pid, n.m.pid) });
    return cx;
  };
  place(root, 0, 0);
  return { boxes, lines, marriages };
}

// ---------- rysunek ----------
function graphSvg(ix, lay) {
  const { w: BW, h: BH } = GBOX;
  const xs = lay.boxes.map((b) => b.x), ys = lay.boxes.map((b) => b.y);
  const minX = Math.min(...xs) - 20, minY = Math.min(...ys) - 20;
  const W = Math.max(...xs) + BW + 20 - minX, H = Math.max(...ys) + BH + 20 - minY;
  const clip = (s, n) => (s.length > n ? s.slice(0, n - 1) + "…" : s);
  const box = (b) => {
    const p = ix.byId.get(b.id); if (!p) return "";
    const name = `${p.last_name} ${p.first_name}`.trim();
    const cls = `gbox ${b.spouse ? "spouse" : ""} ${b.root ? "root" : ""} ${b.dup ? "dup" : ""} g-${p.gender}`;
    return `<g class="${cls}" data-id="${b.id}" transform="translate(${b.x},${b.y})"><rect width="${BW}" height="${BH}" rx="7"/><rect class="stripe" width="5" height="${BH}" rx="2"/>
      <text x="14" y="21" class="gname">${esc(clip(name, 21))}</text><text x="14" y="38" class="gyears">${esc(b.dup ? "↺ " + t("graph.again") : years(p))}</text><title>${esc(name)} ${esc(years(p))}</title></g>`;
  };
  const marr = lay.marriages.map((m) => `<g class="gmarr"><line x1="${m.x1}" y1="${m.y}" x2="${m.x2}" y2="${m.y}"/>${m.text ? `<text x="${(m.x1 + m.x2) / 2}" y="${m.y - 4}" text-anchor="middle">${esc(clip(m.text, 19))}<title>${esc(m.text)}</title></text>` : ""}</g>`).join("");
  return { W, H, minX, minY, body: `<path class="glines" d="${lay.lines.join(" ")}"/>${marr}${lay.boxes.map(box).join("")}` };
}

async function graphDialog() {
  const person = state.persons.find((p) => p.id === state.selectedId);
  if (!person) { toast(t("cov.selectPerson"), true); return; }
  const rels = await call("tree_relationships", { treeId: state.treeId });
  const ix = graphIndex(state.persons, rels);
  const name = `${person.last_name} ${person.first_name}`.trim();
  let view = { x: 20, y: 20, k: 1 }, svgInfo = null;
  await openDialog({
    title: t("graph.title", { name }), xl: true, cls: "graphdlg",
    bodyHtml: `<div class="graph-toolbar"><select id="gMode" style="width:auto"><option value="desc">${esc(t("graph.desc"))}</option><option value="anc">${esc(t("graph.anc"))}</option></select>
        <label>${esc(t("graph.depth"))} <select id="gDepth" style="width:auto">${Array.from({ length: 12 }, (_, i) => `<option value="${i + 1}" ${i === 5 ? "selected" : ""}>${i + 1}</option>`).join("")}</select></label>
        <button type="button" id="gOpen" disabled>${esc(t("graph.open"))}</button><button type="button" id="gFit">${esc(t("graph.fit"))}</button><button type="button" id="gPrint">${esc(t("graph.print"))}</button><button type="button" id="gSave">${esc(t("graph.save"))}</button><span class="spacer"></span><span class="hint" id="gInfo"></span></div>
      <div class="graph-view" id="gView"><svg id="gSvg" xmlns="http://www.w3.org/2000/svg"><g id="gRoot"></g></svg></div>`,
    onOpen: (ov) => {
      const viewEl = ov.querySelector("#gView"), svg = ov.querySelector("#gSvg"), root = ov.querySelector("#gRoot");
      const apply = () => root.setAttribute("transform", `translate(${view.x},${view.y}) scale(${view.k})`);
      // whole=true ("Fit"): the whole drawing in the window, even if tiny; when drawing, a minimum of 30% (readable boxes, the rest scrolls).
      const fit = (whole) => {
        if (!svgInfo) return;
        const r = viewEl.getBoundingClientRect();
        const k = Math.min(1, (r.width - 40) / svgInfo.W, (r.height - 40) / svgInfo.H);
        view.k = whole === true ? k : Math.max(k, 0.3);
        view.x = view.k === k ? (r.width - svgInfo.W * k) / 2 - svgInfo.minX * k : 20 - svgInfo.minX * view.k;
        view.y = 20 - svgInfo.minY * view.k; apply();
      };
      const draw = () => {
        const mode = ov.querySelector("#gMode").value, n = +ov.querySelector("#gDepth").value;
        const lay = mode === "desc" ? layoutDescendants(ix, person.id, n) : layoutAncestors(ix, person.id, n);
        svgInfo = graphSvg(ix, lay);
        root.innerHTML = svgInfo.body;
        ov.querySelector("#gInfo").textContent = t("graph.count", { n: lay.boxes.length });
        ov.querySelector("#gOpen").disabled = true; selected = null;
        fit();
      };
      ov.querySelector("#gMode").onchange = draw; ov.querySelector("#gDepth").onchange = draw; ov.querySelector("#gFit").onclick = () => fit(true);
      // panning by dragging, zooming with the wheel toward the cursor
      // We capture the pointer only after a DRAG (>4 px); otherwise a click/double click on a box would hit the background instead of the box.
      let drag = null, moved = false, selected = null;
      const select = (id) => {
        selected = id;
        root.querySelectorAll(".gbox").forEach((g) => g.classList.toggle("sel", g.dataset.id === id));
        const p = ix.byId.get(id);
        ov.querySelector("#gInfo").textContent = p ? `${p.last_name} ${p.first_name} ${years(p)} — ${t("graph.selected")}` : "";
        ov.querySelector("#gOpen").disabled = !id;
      };
      viewEl.addEventListener("pointerdown", (e) => { drag = { x: e.clientX - view.x, y: e.clientY - view.y, sx: e.clientX, sy: e.clientY }; moved = false; });
      viewEl.addEventListener("pointermove", (e) => {
        if (!drag) return;
        if (!moved && Math.hypot(e.clientX - drag.sx, e.clientY - drag.sy) < 5) return;
        if (!moved) { moved = true; viewEl.setPointerCapture(e.pointerId); }
        view.x = e.clientX - drag.x; view.y = e.clientY - drag.y; apply();
      });
      viewEl.addEventListener("pointerup", (e) => {
        if (!moved) { const g = e.target.closest(".gbox"); select(g ? g.dataset.id : null); }
        drag = null;
      });
      const openSelected = async () => { if (!selected) return; const p = await call("get_person", { id: selected }); if (p) await personForm(p); };
      ov.querySelector("#gOpen").onclick = openSelected;
      viewEl.addEventListener("wheel", (e) => {
        e.preventDefault();
        const r = viewEl.getBoundingClientRect(), px = e.clientX - r.left, py = e.clientY - r.top;
        const k = Math.max(0.05, Math.min(3, view.k * (e.deltaY < 0 ? 1.15 : 1 / 1.15)));
        view.x = px - ((px - view.x) / view.k) * k; view.y = py - ((py - view.y) / view.k) * k; view.k = k; apply();
      }, { passive: false });
      root.addEventListener("dblclick", (e) => { const g = e.target.closest(".gbox"); if (g) { select(g.dataset.id); openSelected(); } });
      ov.querySelector("#gPrint").onclick = () => {
        // vector: the whole drawing goes to print/PDF without pan and zoom
        const keep = root.getAttribute("transform"); root.removeAttribute("transform");
        svg.setAttribute("viewBox", `${svgInfo.minX} ${svgInfo.minY} ${svgInfo.W} ${svgInfo.H}`); svg.classList.add("printing");
        document.body.classList.add("print-graph");
        const done = () => { document.body.classList.remove("print-graph"); svg.classList.remove("printing"); svg.removeAttribute("viewBox"); root.setAttribute("transform", keep); window.removeEventListener("afterprint", done); };
        window.addEventListener("afterprint", done);
        window.print();
      };
      ov.querySelector("#gSave").onclick = async () => {
        const path = await window.__TAURI__.dialog.save({ title: t("graph.save"), defaultPath: `${name}.svg`, filters: [{ name: "SVG", extensions: ["svg"] }] });
        if (!path) return;
        const css = ".glines{fill:none;stroke:#8a8a80;stroke-width:1.4}.gbox rect:first-child{fill:#fff;stroke:#555;stroke-width:1.2}.gbox.spouse rect:first-child{stroke-dasharray:5 3}.gbox.root rect:first-child{stroke:#185fa5;stroke-width:2.4}.stripe{fill:#999}.g-Male .stripe{fill:#5b9bd5}.g-Female .stripe{fill:#e07b9b}.gname{font:600 12px sans-serif;fill:#222}.gyears{font:11px sans-serif;fill:#666}.gmarr line{stroke:#c53030;stroke-width:1.6}.gmarr text{font:10px sans-serif;fill:#c53030}";
        const text = `<?xml version="1.0" encoding="UTF-8"?>\n<svg xmlns="http://www.w3.org/2000/svg" viewBox="${svgInfo.minX} ${svgInfo.minY} ${svgInfo.W} ${svgInfo.H}" width="${svgInfo.W}" height="${svgInfo.H}"><style>${css}</style>${svgInfo.body}</svg>`;
        await call("save_text_file", { path, text }); toast(t("graph.saved"));
      };
      draw();
    },
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
  });
}
