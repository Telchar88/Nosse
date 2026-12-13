// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Structured date entry: [qualifier] [day] [month from a list] [year].
// Builds a readable text ("22 lutego 1968", "ok. 1918", "1809") and keeps it as plain text (incomplete dates are allowed).
// KEY: when the user touches nothing, the value stays the ORIGINAL text (this protects notations that cannot be
// built from the controls: "między 1734 a 1793", "I kwartał 1900", "11.11.1966r."). Month names and qualifiers come
// from the language dictionary (date.*); when reading we always recognize Polish ones too, because that is what existing data uses.
//
// Usage: <input type="hidden" data-k="birth_date"> + <div class="dateentry"></div> right next to it;
// DateEntry.attach(container, hidden) fills the controls from hidden.value and then keeps updating hidden.value + fires "input".

const DateEntry = (() => {
  const PL = {
    q: ["", "ok.", "przed", "po"],
    nom: ["styczeń", "luty", "marzec", "kwiecień", "maj", "czerwiec", "lipiec", "sierpień", "wrzesień", "październik", "listopad", "grudzień"],
    gen: ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"],
  };

  // Lists in the current language (with a Polish fallback).
  function cur() {
    return {
      q: tv("date.qualifiers") || PL.q,
      nom: tv("date.monthsNom") || PL.nom,
      gen: tv("date.monthsGen") || PL.gen,
    };
  }

  // All the lists we use to recognize text: the current language + Polish.
  function readers() {
    const c = cur();
    return c.nom === PL.nom ? [PL] : [c, PL];
  }

  const startsWithWord = (s, w) => w && s.toLowerCase().startsWith(w.toLowerCase() + " ");

  // Splits text into parts: { q: qualifier index (0 = none), year, month (1-12 or 0), day (1-31 or 0), dotted }.
  function parse(raw) {
    const out = { q: 0, year: "", month: 0, day: 0 };
    let s = (raw || "").trim();
    if (!s) return out;
    const rs = readers();
    outer: for (const r of rs) {
      for (let i = 1; i < r.q.length; i++) {
        if (startsWithWord(s, r.q[i])) { out.q = i; s = s.slice(r.q[i].length).trim(); break outer; }
      }
    }
    const dot = /(\d{1,2})\.(\d{1,2})\.(\d{4})/.exec(s);
    if (dot) {
      out.day = +dot[1] >= 1 && +dot[1] <= 31 ? +dot[1] : 0;
      out.month = +dot[2] >= 1 && +dot[2] <= 12 ? +dot[2] : 0;
      out.year = dot[3];
      return out;
    }
    const ym = /(?<!\d)(1[5-9]\d{2}|20\d{2})(?!\d)/.exec(s);
    if (ym) out.year = ym[1];
    const low = s.toLowerCase();
    month: for (let i = 0; i < 12; i++) {
      for (const r of rs) {
        if (low.includes(r.gen[i].toLowerCase()) || low.includes(r.nom[i].toLowerCase())) { out.month = i + 1; break month; }
      }
    }
    const dm = /^(\d{1,2})\.?\s/.exec(s);
    if (dm && +dm[1] >= 1 && +dm[1] <= 31) out.day = +dm[1];
    return out;
  }

  // Builds date text from parts (the month in the genitive).
  function compose({ q, day, month, year }) {
    const c = cur();
    const parts = [];
    // "22 lutego 1968", "22 February 1968", but "22. Februar 1968": the day's notation comes from the dictionary
    if (day) parts.push(t("date.dayFormat", { d: day }));
    if (month) parts.push(c.gen[month - 1]);
    const y = String(year || "").trim();
    if (y) parts.push(y);
    if (!parts.length) return "";
    return ((q > 0 ? c.q[q] + " " : "") + parts.join(" ")).trim();
  }

  // Year/month/day from date text for sorting (0 = unknown). The qualifier is ignored.
  function dateParts(raw) {
    const p = parse(raw);
    return { year: +p.year || 0, month: p.month, day: p.day };
  }

  // A yyyyMMdd sort key; no year = at the end of the list.
  function sortKey(raw) {
    const p = dateParts(raw);
    return p.year ? p.year * 10000 + p.month * 100 + p.day : Number.MAX_SAFE_INTEGER;
  }

  function attach(box, hidden) {
    const c = cur();
    const original = (hidden.value || "").trim();
    box.innerHTML = `<select class="de-q" aria-label="${esc(t("date.qualifier"))}">${c.q.map((x, i) => `<option value="${i}">${esc(i ? x : t("date.exact"))}</option>`).join("")}</select>
      <select class="de-d" aria-label="${esc(t("date.day"))}"><option value="0"></option>${Array.from({ length: 31 }, (_, i) => `<option value="${i + 1}">${i + 1}</option>`).join("")}</select>
      <select class="de-m" aria-label="${esc(t("date.month"))}"><option value="0">${esc(t("date.monthPh"))}</option>${c.nom.map((m, i) => `<option value="${i + 1}">${esc(m)}</option>`).join("")}</select>
      <input class="de-y" maxlength="4" inputmode="numeric" placeholder="${esc(t("date.year"))}" aria-label="${esc(t("date.year"))}">`;
    const q = box.querySelector(".de-q"), d = box.querySelector(".de-d"), m = box.querySelector(".de-m"), y = box.querySelector(".de-y");
    const p = parse(original);
    q.value = p.q; d.value = p.day; m.value = p.month; y.value = p.year;
    const read = () => ({ q: +q.value, day: +d.value, month: +m.value, year: y.value });
    const initial = compose(read());
    const update = () => {
      y.value = y.value.replace(/\D/g, "");
      const composed = compose(read());
      // Nothing changed relative to the loaded value -> the original unchanged.
      hidden.value = composed === initial && original ? original : composed;
      hidden.dispatchEvent(new Event("input", { bubbles: true }));
    };
    [q, d, m, y].forEach((el) => el.addEventListener(el === y ? "input" : "change", update));
  }

  return { attach, parse, compose, dateParts, sortKey };
})();
