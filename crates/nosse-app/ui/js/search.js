// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Searching for a person (and their grave) in online services from Options → Online services. Depends on base.js (and the following basic files) and i18n.js.
// The data comes from the FORM (also unsaved): the maiden name takes precedence when searching for a person, because birth records
// are indexed under it; when searching for a grave the current surname and the place of death count (and when missing — of birth).

async function searchDialog(ov, category) {
  const v = (k) => (ov.querySelector(`[data-k="${k}"]`)?.value ?? "").trim();
  const grave = category === "grave";
  const first = v("first_name").split(/\s+/)[0] || "";
  const last = grave ? v("last_name") || v("maiden_name") : v("maiden_name") || v("last_name");
  if (!first && !last) { toast(t("search.noName"), true); return; }
  const query = {
    first_name: first, last_name: last,
    locality: grave ? v("death_place") || v("birth_place") : v("birth_place"),
    voivodeship: grave ? v("death_voivodeship") || v("birth_voivodeship") : v("birth_voivodeship"),
    country: grave ? v("death_country") || v("birth_country") : v("birth_country"),
  };
  const links = await call("search_links", { category, query });
  if (!links.length) { toast(t("search.empty"), true); return; }
  await openDialog({
    title: t(grave ? "search.titleGrave" : "search.title", { name: `${first} ${last}`.trim() }),
    bodyHtml: `<div class="btnrow" style="margin-bottom:8px"><button type="button" id="seAll">${esc(t("search.all"))}</button><button type="button" id="seNone">${esc(t("search.none"))}</button></div>
      <div id="seList">${links.map((l, i) => `<label class="radios" style="display:flex;margin:4px 0"><input type="checkbox" data-i="${i}" checked> ${esc(l.name)}</label>`).join("")}</div>
      <div class="hint" style="margin-top:8px">${esc(t("search.hint"))}</div>`,
    onOpen: (d) => {
      const boxes = () => [...d.querySelectorAll("#seList input")];
      d.querySelector("#seAll").onclick = () => boxes().forEach((b) => (b.checked = true));
      d.querySelector("#seNone").onclick = () => boxes().forEach((b) => (b.checked = false));
    },
    buttons: [{ id: "no", label: t("cancel") }, { id: "ok", label: t("search.open"), cls: "primary",
      collect: (d) => {
        const picked = [...d.querySelectorAll("#seList input:checked")].map((b) => links[+b.dataset.i]);
        if (!picked.length) { toast(t("search.pick"), true); return undefined; }
        return picked;
      },
      action: async (picked) => { for (const l of picked) await invoke("open_url", { url: l.url }); } }],
  });
}
