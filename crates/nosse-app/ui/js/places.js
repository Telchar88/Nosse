// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// The "Place index" window (the whole database, read-only): counts of DISTINCT people per locality from births, deaths, weddings,
// events and residences. Grouping spelling variants (on by default) joins e.g. "Barwald Gorny" and "Barwałd Górny, Domus 83".

async function placesDialog() {
  await openDialog({
    title: t("pl.title"), wide: true, fixed: true,
    bodyHtml: `<div class="btnrow" style="margin-bottom:8px"><input id="plQ" placeholder="${esc(t("pl.filter"))}" style="max-width:260px">
        <label class="radios"><input type="checkbox" id="plGroup" checked> ${esc(t("pl.group"))}</label><span class="spacer"></span><span id="plCount" class="hint"></span></div>
      <div class="minitable" style="max-height:none"><table><thead><tr><th>${esc(t("fact.place"))}</th><th>${esc(t("pl.people"))}</th><th>${esc(t("pl.births"))}</th><th>${esc(t("pl.deaths"))}</th><th>${esc(t("pl.marriages"))}</th><th>${esc(t("pl.events"))}</th><th>${esc(t("pl.residences"))}</th></tr></thead><tbody id="plBody"></tbody></table></div>
      <div class="hint" style="margin-top:6px">${esc(t("pl.hint"))}</div>`,
    onOpen: (ov) => {
      const body = ov.querySelector("#plBody"), q = ov.querySelector("#plQ"), group = ov.querySelector("#plGroup");
      let rows = [];
      const draw = () => {
        const term = q.value.trim();
        const list = rows.filter((r) => !term || matchesPrefix(r.name, term) || r.name.toLowerCase().includes(term.toLowerCase()));
        ov.querySelector("#plCount").textContent = t("pl.count", { n: list.length });
        body.innerHTML = list.map((r) => `<tr><td>${esc(r.name)}</td><td><b>${r.people}</b></td><td>${r.births || ""}</td><td>${r.deaths || ""}</td><td>${r.marriages || ""}</td><td>${r.events || ""}</td><td>${r.residences || ""}</td></tr>`).join("");
      };
      const load = async () => { rows = await call("place_index", { group: group.checked }); draw(); };
      q.oninput = draw; group.onchange = load;
      load(); q.focus();
    },
    buttons: [{ id: "ok", label: t("about.close"), cls: "primary" }],
  });
}
