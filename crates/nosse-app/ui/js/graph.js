// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// The graphical tree (read-only): DESCENDANTS (a person + spouses in separate boxes, children under the couple), ANCESTORS
// (a pedigree: father and mother above the child) - both vertical or horizontal - or a FAN CHART of the ancestors in rings,
// coloured by the main lines. The layout is computed here (measuring subtree widths, then placing), drawing is SVG,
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

// ---------- geometry ----------
// The layouts work in abstract coordinates: u = across a generation (siblings, spouses), v = along the generations.
// Vertical drawing: x = u, y = v. Horizontal drawing: x = v, y = u (generations go from left to right).
// bu/bv = the size of a box along u/v; the gaps are tighter across in the horizontal drawing, because there a box is only 54 px high.
function graphGeom(horizontal) {
  return horizontal
    ? { horizontal, bu: GBOX.h, bv: GBOX.w, gx: 10, sg: 30, gy: 60 }
    : { horizontal, bu: GBOX.w, bv: GBOX.h, gx: GBOX.gx, sg: GBOX.sg, gy: GBOX.gy };
}
const graphPt = (G, u, v) => (G.horizontal ? `${v},${u}` : `${u},${v}`);
const graphSeg = (G, u1, v1, u2, v2) => `M${graphPt(G, u1, v1)} L${graphPt(G, u2, v2)}`;
const graphBox = (G, u, v, extra) => ({ ...extra, x: G.horizontal ? v : u, y: G.horizontal ? u : v });
// A marriage line across the generation axis: from u1 to u2 at depth v. The date goes above the line (vertical drawing)
// or to the left of it (horizontal drawing: the line is vertical, the gap between spouses is narrow and the line to the children
// leaves to the right).
function graphMarriage(G, u1, u2, v, text) {
  if (!G.horizontal) return { x1: u1, y1: v, x2: u2, y2: v, tx: (u1 + u2) / 2, ty: v - 4, anchor: "middle", max: 19, text };
  return { x1: v, y1: u1, x2: v, y2: u2, tx: v - 5, ty: (u1 + u2) / 2 + 3.5, anchor: "end", max: 12, text };
}

// ---------- DESCENDANTS ----------
function layoutDescendants(ix, rootId, maxDepth, G) {
  const seen = new Set();
  const { bu: BU, bv: BV, gx: GX, sg: SG, gy: GY } = G;
  const build = (pid, depth) => {
    if (seen.has(pid)) return { pid, dup: true, width: BU, groups: [], spouses: [] };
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
    const headW = BU * (1 + sp.length) + SG * sp.length;
    const allKids = gl.flatMap((g) => g.kids);
    const kidsW = allKids.reduce((a, k) => a + k.width, 0) + GX * Math.max(0, allKids.length - 1);
    return { pid, spouses: sp, groups: gl, headW, kidsW, width: Math.max(headW, kidsW) };
  };
  const root = build(rootId, 0);
  const boxes = [], lines = [], marriages = [];
  const place = (n, u0, depth) => {
    const v = depth * (BV + GY);
    if (n.dup) { boxes.push(graphBox(G, u0 + (n.width - BU) / 2, v, { id: n.pid, dup: true })); return; }
    const hu = u0 + (n.width - n.headW) / 2;
    boxes.push(graphBox(G, hu, v, { id: n.pid, root: depth === 0 }));
    const centers = { [n.pid]: hu + BU / 2 };
    n.spouses.forEach((s, i) => {
      const su = hu + (i + 1) * (BU + SG);
      boxes.push(graphBox(G, su, v, { id: s, spouse: true }));
      centers[s] = su + BU / 2;
      marriages.push(graphMarriage(G, hu + i * (BU + SG) + BU, su, v + BV / 2, ix.marriage(n.pid, s)));
    });
    let ku = u0 + (n.width - n.kidsW) / 2;
    n.groups.forEach((g, gi) => {
      const pairU = g.spouse ? (centers[n.pid] + centers[g.spouse]) / 2 : centers[n.pid];
      const busV = v + BV + 14 + (gi % 3) * 6;
      const cu = [];
      for (const k of g.kids) { place(k, ku, depth + 1); cu.push(ku + k.width / 2); ku += k.width + GX; }
      const fromV = g.spouse ? v + BV / 2 : v + BV;
      lines.push(graphSeg(G, pairU, fromV, pairU, busV), graphSeg(G, Math.min(pairU, ...cu), busV, Math.max(pairU, ...cu), busV));
      cu.forEach((c) => lines.push(graphSeg(G, c, busV, c, v + BV + GY)));
    });
  };
  place(root, 0, 0);
  return { boxes, lines, marriages };
}

// ---------- ANCESTORS ----------
// Vertical: the root at the bottom, parents above. Horizontal: the root on the left, parents to the right.
function layoutAncestors(ix, rootId, gens, G) {
  const { bu: BU, bv: BV, sg: SG, gy: GY } = G;
  const seen = new Set();
  const build = (pid, g) => {
    if (seen.has(pid)) return { pid, dup: true, width: BU };
    seen.add(pid);
    const par = ix.parents.get(pid) ?? {};
    const f = g < gens && par.father ? build(par.father, g + 1) : null;
    const m = g < gens && par.mother ? build(par.mother, g + 1) : null;
    const parentsW = (f ? f.width : 0) + (m ? m.width : 0) + (f && m ? SG : 0);
    return { pid, f, m, width: Math.max(BU, parentsW), parentsW };
  };
  const root = build(rootId, 0);
  const depthOf = (n) => (n ? 1 + Math.max(depthOf(n.f), depthOf(n.m)) : 0);
  const rows = depthOf(root);
  const boxes = [], lines = [], marriages = [];
  const place = (n, u0, g) => {
    const v = (G.horizontal ? g : rows - 1 - g) * (BV + GY);
    const cu = u0 + n.width / 2;
    boxes.push(graphBox(G, cu - BU / 2, v, { id: n.pid, root: g === 0, dup: n.dup }));
    if (n.dup || (!n.f && !n.m)) return cu;
    let pu = u0 + (n.width - n.parentsW) / 2;
    const centers = [];
    for (const p of [n.f, n.m]) { if (!p) continue; centers.push(place(p, pu, g + 1)); pu += p.width + SG; }
    // ce = the edge of the child facing its parents, pe = the edge of the parents facing the child
    const ce = G.horizontal ? v + BV : v, pe = G.horizontal ? v + BV + GY : v - GY;
    const busV = (ce + pe) / 2;
    lines.push(graphSeg(G, cu, ce, cu, busV), graphSeg(G, Math.min(...centers), busV, Math.max(...centers), busV));
    centers.forEach((c) => lines.push(graphSeg(G, c, busV, c, pe)));
    if (n.f && n.m) marriages.push(graphMarriage(G, centers[0] + BU / 2, centers[1] - BU / 2, G.horizontal ? pe + BV / 2 : pe - BV / 2, ix.marriage(n.f.pid, n.m.pid)));
    return cu;
  };
  place(root, 0, 0);
  return { boxes, lines, marriages };
}

// ---------- drawing (boxes) ----------
function graphSvg(ix, lay) {
  const { w: BW, h: BH } = GBOX;
  const xs = lay.boxes.map((b) => b.x), ys = lay.boxes.map((b) => b.y);
  const minX = Math.min(...xs) - 20, minY = Math.min(...ys) - 20;
  const W = Math.max(...xs) + BW + 20 - minX, H = Math.max(...ys) + BH + 20 - minY;
  const box = (b) => {
    const p = ix.byId.get(b.id); if (!p) return "";
    const name = `${p.last_name} ${p.first_name}`.trim();
    const cls = `gbox ${b.spouse ? "spouse" : ""} ${b.root ? "root" : ""} ${b.dup ? "dup" : ""} g-${p.gender}`;
    return `<g class="${cls}" data-id="${b.id}" transform="translate(${b.x},${b.y})"><rect width="${BW}" height="${BH}" rx="7"/><rect class="stripe" width="5" height="${BH}" rx="2"/>
      <text x="14" y="21" class="gname">${esc(graphClip(name, 21))}</text><text x="14" y="38" class="gyears">${esc(b.dup ? "↺ " + t("graph.again") : years(p))}</text><title>${esc(name)} ${esc(years(p))}</title></g>`;
  };
  const marr = lay.marriages.map((m) => `<g class="gmarr"><line x1="${m.x1}" y1="${m.y1}" x2="${m.x2}" y2="${m.y2}"/>${m.text ? `<text x="${m.tx}" y="${m.ty}" text-anchor="${m.anchor}">${esc(graphClip(m.text, m.max))}<title>${esc(m.text)}</title></text>` : ""}</g>`).join("");
  return { W, H, minX, minY, count: lay.boxes.length, body: `<path class="glines" d="${lay.lines.join(" ")}"/>${marr}${lay.boxes.map(box).join("")}` };
}
const graphClip = (s, n) => (s.length > n ? s.slice(0, Math.max(1, n - 1)) + "…" : s);

// ---------- FAN CHART (ancestors in rings) ----------
// Sectors are placed by the ancestor numbering (Ahnentafel: father of n = 2n, mother = 2n+1), so the father's line is always on the left
// and the mother's on the right, and an empty sector is a known gap (the parent of a known person) - a research target.
// The colours follow the MAIN LINES: the four grandparents (4-7) or the two sides (father/mother); deeper generations are lighter.
const FAN = { r0: 66, tangential: 82, radial: 132, maxGens: 10 };
const FAN_HUES = { lines4: [212, 150, 28, 320], lines2: [212, 350] };

function fanNumbers(ix, rootId, gens) {
  const num = new Map([[1, rootId]]);
  for (let g = 0; g < gens; g++) {
    for (let n = 2 ** g; n < 2 ** (g + 1); n++) {
      const pid = num.get(n); if (!pid) continue;
      const par = ix.parents.get(pid) ?? {};
      if (par.father) num.set(2 * n, par.father);
      if (par.mother) num.set(2 * n + 1, par.mother);
    }
  }
  return num;
}

// The colour of sector n in generation g (as an hsl() text, so it survives the SVG export without the program's stylesheet).
function fanColor(n, g, colorBy, gender) {
  const light = Math.min(91, 66 + g * 3.2);
  if (colorBy === "gender") return gender === "Male" ? `hsl(212,60%,${light}%)` : gender === "Female" ? `hsl(340,60%,${light}%)` : `hsl(40,10%,${light}%)`;
  const parts = colorBy === "lines2" ? 1 : 2;
  if (g === 0) return "hsl(45,30%,90%)";
  // the parents in the "4 lines" view stand above two lines each, so they get a neutral colour
  if (g < parts) return `hsl(45,18%,${light + 8}%)`;
  return `hsl(${FAN_HUES[colorBy][(n - 2 ** g) >> (g - parts)]},55%,${light}%)`;
}

function layoutFan(ix, rootId, gens, span, colorBy) {
  gens = Math.min(gens, FAN.maxGens);
  const num = fanNumbers(ix, rootId, gens);
  const rad = Math.PI / 180, start = -span / 2;
  const pol = (r, a) => [+(r * Math.sin(a * rad)).toFixed(2), +(-r * Math.cos(a * rad)).toFixed(2)];
  const sector = (r1, r2, a0, a1) => {
    const large = a1 - a0 > 180 ? 1 : 0;
    const [x1, y1] = pol(r2, a0), [x2, y2] = pol(r2, a1), [x3, y3] = pol(r1, a1), [x4, y4] = pol(r1, a0);
    return `M${x1},${y1} A${r2},${r2} 0 ${large} 1 ${x2},${y2} L${x3},${y3} A${r1},${r1} 0 ${large} 0 ${x4},${y4} Z`;
  };
  const parts = [];
  let r = FAN.r0, count = 1, gaps = 0;
  const seenPid = new Set([rootId]);
  for (let g = 1; g <= gens; g++) {
    const slot = span / 2 ** g;
    // Tangential text (across the radius) while a sector is wide enough for a name; further out the names run along the radius.
    const tang = (r + FAN.tangential / 2) * slot * rad >= 118;
    const th = tang ? FAN.tangential : FAN.radial, r2 = r + th, rm = r + th / 2;
    const arc = rm * slot * rad;
    for (let n = 2 ** g; n < 2 ** (g + 1); n++) {
      const a0 = start + (n - 2 ** g) * slot, a1 = a0 + slot, am = (a0 + a1) / 2;
      const pid = num.get(n);
      if (!pid) {
        // a gap only where the child is known; unknown people's parents are not drawn at all
        if (num.has(n >> 1)) { gaps++; parts.push(`<path class="gfan-gap" d="${sector(r, r2, a0, a1)}"><title>${esc(t("graph.fanGap"))}</title></path>`); }
        continue;
      }
      count++;
      const p = ix.byId.get(pid);
      const dup = seenPid.has(pid); seenPid.add(pid);
      const name = p ? `${p.last_name} ${p.first_name}`.trim() : "?";
      const yrs = p ? years(p) : "";
      let text = "";
      const [cx, cy] = pol(rm, am), an = (am + 360) % 360;
      if (tang) {
        const rot = an > 90 && an < 270 ? an + 180 : an, chars = Math.floor((arc - 8) / 6.6);
        const ls = [p?.last_name || "", p?.first_name || "", (dup ? "↺ " : "") + yrs].filter(Boolean);
        const lh = 13, y0 = -((ls.length - 1) * lh) / 2 + 4;
        text = ls.map((s, i) => `<text class="${i === 0 ? "gfan-n" : "gfan-y"}" x="0" y="${y0 + i * lh}">${esc(graphClip(s, chars))}</text>`).join("");
        text = `<g transform="translate(${cx},${cy}) rotate(${rot.toFixed(2)})">${text}</g>`;
      } else if (arc >= 9) {
        const rot = an <= 180 ? an - 90 : an + 90, chars = Math.floor((th - 10) / 6.2);
        const ls = arc >= 25 ? [name, (dup ? "↺ " : "") + yrs].filter(Boolean) : [name];
        const lh = 12, y0 = -((ls.length - 1) * lh) / 2 + 3.5;
        text = ls.map((s, i) => `<text class="${i === 0 ? "gfan-n" : "gfan-y"}" x="0" y="${y0 + i * lh}">${esc(graphClip(s, chars))}</text>`).join("");
        text = `<g transform="translate(${cx},${cy}) rotate(${rot.toFixed(2)})">${text}</g>`;
      }
      const fill = fanColor(n, g, colorBy, p?.gender);
      parts.push(`<g class="gbox gfan ${dup ? "dup" : ""}" data-id="${pid}"><path d="${sector(r, r2, a0, a1)}" style="fill:${fill}"/>${text}<title>${n}. ${esc(name)} ${esc(yrs)}</title></g>`);
    }
    r = r2;
  }
  const rootP = ix.byId.get(rootId);
  const rootLines = [rootP?.last_name || "", rootP?.first_name || "", rootP ? years(rootP) : ""].filter(Boolean);
  const rootText = rootLines.map((s, i) => `<text class="${i === 0 ? "gfan-n" : "gfan-y"}" x="0" y="${-((rootLines.length - 1) * 13) / 2 + 4 + i * 13}">${esc(graphClip(s, 16))}</text>`).join("");
  parts.push(`<g class="gbox gfan root" data-id="${rootId}"><circle r="${FAN.r0}" style="fill:${fanColor(1, 0, colorBy, rootP?.gender)}"/>${rootText}</g>`);
  // The legend: who starts each main line (the grandparents, or the parents). It is part of the drawing, so it is printed and exported.
  const heads = colorBy === "gender" ? [] : colorBy === "lines2" ? [2, 3] : [4, 5, 6, 7];
  const R = r;
  const minX = -R - 20, legendH = heads.length ? 22 + heads.length * 18 : 0;
  const minY = -R - 20 - legendH;
  heads.forEach((n, i) => {
    const p = ix.byId.get(num.get(n));
    // a line is named by the surname it carries: a woman's maiden name when it is known
    const line = p ? (p.gender === "Female" && p.maiden_name) || p.last_name : "";
    const label = p ? `${line} — ${p.first_name}${p.last_name !== line ? " " + p.last_name : ""}${years(p) ? ", " + years(p) : ""}` : t("graph.fanUnknown");
    const y = minY + 26 + i * 18;
    parts.push(`<g class="gfan-legend"><rect x="${minX + 10}" y="${y - 11}" width="14" height="14" rx="3" style="fill:${fanColor(n, colorBy === "lines2" ? 1 : 2, colorBy)}"/><text x="${minX + 30}" y="${y}">${esc(label)}</text></g>`);
  });
  if (heads.length) parts.push(`<text class="gfan-legend-t" x="${minX + 10}" y="${minY + 10}">${esc(t("graph.fanLegend"))}</text>`);
  const bottom = span <= 180 ? FAN.r0 + 20 : R + 20;
  return { W: 2 * R + 40, H: bottom - minY, minX, minY, count, gaps, body: parts.join("") };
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
    bodyHtml: `<div class="graph-toolbar"><select id="gMode" style="width:auto"><option value="desc">${esc(t("graph.desc"))}</option><option value="anc">${esc(t("graph.anc"))}</option><option value="fan">${esc(t("graph.fan"))}</option></select>
        <label>${esc(t("graph.depth"))} <select id="gDepth" style="width:auto">${Array.from({ length: 12 }, (_, i) => `<option value="${i + 1}" ${i === 5 ? "selected" : ""}>${i + 1}</option>`).join("")}</select></label>
        <label class="g-tree">${esc(t("graph.layout"))} <select id="gOrient" style="width:auto"><option value="v">${esc(t("graph.vertical"))}</option><option value="h">${esc(t("graph.horizontal"))}</option></select></label>
        <label class="g-fan">${esc(t("graph.span"))} <select id="gSpan" style="width:auto">${[360, 270, 180].map((a) => `<option value="${a}">${a}°</option>`).join("")}</select></label>
        <label class="g-fan">${esc(t("graph.colors"))} <select id="gColor" style="width:auto"><option value="lines4">${esc(t("graph.col.lines4"))}</option><option value="lines2">${esc(t("graph.col.lines2"))}</option><option value="gender">${esc(t("graph.col.gender"))}</option></select></label>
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
        ov.querySelectorAll(".g-fan").forEach((el) => { el.hidden = mode !== "fan"; });
        ov.querySelectorAll(".g-tree").forEach((el) => { el.hidden = mode === "fan"; });
        let info;
        if (mode === "fan") {
          svgInfo = layoutFan(ix, person.id, n, +ov.querySelector("#gSpan").value, ov.querySelector("#gColor").value);
          info = t("graph.fanCount", { n: svgInfo.count, g: svgInfo.gaps }) + (n > FAN.maxGens ? " " + t("graph.fanMax", { n: FAN.maxGens }) : "");
        } else {
          const G = graphGeom(ov.querySelector("#gOrient").value === "h");
          svgInfo = graphSvg(ix, mode === "desc" ? layoutDescendants(ix, person.id, n, G) : layoutAncestors(ix, person.id, n, G));
          info = t("graph.count", { n: svgInfo.count });
        }
        root.innerHTML = svgInfo.body;
        ov.querySelector("#gInfo").textContent = info;
        ov.querySelector("#gOpen").disabled = true; selected = null;
        fit();
      };
      for (const id of ["#gMode", "#gDepth", "#gOrient", "#gSpan", "#gColor"]) ov.querySelector(id).onchange = draw; ov.querySelector("#gFit").onclick = () => fit(true);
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
        const css = ".glines{fill:none;stroke:#8a8a80;stroke-width:1.4}.gbox rect:first-child{fill:#fff;stroke:#555;stroke-width:1.2}.gbox.spouse rect:first-child{stroke-dasharray:5 3}.gbox.root rect:first-child{stroke:#185fa5;stroke-width:2.4}.stripe{fill:#999}.g-Male .stripe{fill:#5b9bd5}.g-Female .stripe{fill:#e07b9b}.gname{font:600 12px sans-serif;fill:#222}.gyears{font:11px sans-serif;fill:#666}.gmarr line{stroke:#c53030;stroke-width:1.6}.gmarr text{font:10px sans-serif;fill:#c53030}.gfan path,.gfan circle{stroke:#fff;stroke-width:1}.gfan-gap{fill:none;stroke:#999;stroke-dasharray:4 3}.gfan-n{font:600 11px sans-serif;fill:#222;text-anchor:middle}.gfan-y{font:10px sans-serif;fill:#444;text-anchor:middle}.gfan-legend text,.gfan-legend-t{font:12px sans-serif;fill:#222}.gfan-legend-t{font-weight:600}";
        const text = `<?xml version="1.0" encoding="UTF-8"?>\n<svg xmlns="http://www.w3.org/2000/svg" viewBox="${svgInfo.minX} ${svgInfo.minY} ${svgInfo.W} ${svgInfo.H}" width="${svgInfo.W}" height="${svgInfo.H}"><style>${css}</style>${svgInfo.body}</svg>`;
        await call("save_text_file", { path, text }); toast(t("graph.saved"));
      };
      draw();
    },
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
  });
}
