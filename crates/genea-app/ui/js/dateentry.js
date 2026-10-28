// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Strukturalne wpisywanie daty (port DateEntry.cs): [kwalifikator] [dzień] [miesiąc z listy] [rok].
// Składa czytelny zapis ("22 lutego 1968", "ok. 1918", "1809") i trzyma go jako zwykły tekst (daty niepełne są dozwolone).
// KLUCZOWE: gdy użytkownik niczego nie ruszy, wartość zostaje ORYGINALNYM tekstem (chroni zapisy, których nie da się
// złożyć z kontrolek: "między 1734 a 1793", "I kwartał 1900", "11.11.1966r."). Nazwy miesięcy i kwalifikatory pochodzą
// ze słownika języka (date.*); przy odczycie rozpoznajemy zawsze także polskie, bo takie są dane z wersji Windows.
//
// Użycie: <input type="hidden" data-k="birth_date"> + <div class="dateentry"></div> tuż obok;
// DateEntry.attach(container, hidden) wypełnia kontrolki z hidden.value i dalej aktualizuje hidden.value + wysyła "input".

const DateEntry = (() => {
  const PL = {
    q: ["", "ok.", "przed", "po"],
    nom: ["styczeń", "luty", "marzec", "kwiecień", "maj", "czerwiec", "lipiec", "sierpień", "wrzesień", "październik", "listopad", "grudzień"],
    gen: ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"],
  };

  // Listy w bieżącym języku (z zapasem w polskim).
  function cur() {
    return {
      q: tv("date.qualifiers") || PL.q,
      nom: tv("date.monthsNom") || PL.nom,
      gen: tv("date.monthsGen") || PL.gen,
    };
  }

  // Wszystkie listy, których używamy do rozpoznawania tekstu: bieżący język + polski.
  function readers() {
    const c = cur();
    return c.nom === PL.nom ? [PL] : [c, PL];
  }

  const startsWithWord = (s, w) => w && s.toLowerCase().startsWith(w.toLowerCase() + " ");

  // Rozbiera tekst na części: { q: indeks kwalifikatora (0 = brak), year, month (1-12 lub 0), day (1-31 lub 0), dotted }.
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
    const dm = /^(\d{1,2})\s/.exec(s);
    if (dm && +dm[1] >= 1 && +dm[1] <= 31) out.day = +dm[1];
    return out;
  }

  // Składa tekst daty z części (miesiąc w dopełniaczu).
  function compose({ q, day, month, year }) {
    const c = cur();
    const parts = [];
    if (day) parts.push(String(day));
    if (month) parts.push(c.gen[month - 1]);
    const y = String(year || "").trim();
    if (y) parts.push(y);
    if (!parts.length) return "";
    return ((q > 0 ? c.q[q] + " " : "") + parts.join(" ")).trim();
  }

  // Rok/miesiąc/dzień z tekstu daty do sortowania (0 = nieznane). Kwalifikator pomijany.
  function dateParts(raw) {
    const p = parse(raw);
    return { year: +p.year || 0, month: p.month, day: p.day };
  }

  // Klucz sortowania rrrrMMdd; brak roku = na koniec listy (jak DateSortKey w wersji C#).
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
      // Nic nie zmieniono względem wczytanej wartości -> oryginał bez zmian.
      hidden.value = composed === initial && original ? original : composed;
      hidden.dispatchEvent(new Event("input", { bubbles: true }));
    };
    [q, d, m, y].forEach((el) => el.addEventListener(el === y ? "input" : "change", update));
  }

  return { attach, parse, compose, dateParts, sortKey };
})();
