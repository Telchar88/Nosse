// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Wielojęzyczność: słowniki w i18n/<kod>.js dopisują się do window.I18N.dict[<kod>].
// Dodanie języka = nowy plik słownika + wpis w LANGS + <script> w index.html.
// W HTML: data-i18n (tekst), data-i18n-ph (placeholder), data-i18n-title (podpowiedź).
// Liczby mnogie: klucze z końcówką _one / _few / _many / _other (wybór przez Intl.PluralRules), patrz tn().
window.I18N = {
  dict: {},
  lang: "pl",
  LANGS: { pl: "Polski", en: "English" },
  fallback: "pl",
};

function detectLang() {
  let saved = null;
  try { saved = localStorage.getItem("genea.lang"); } catch { /* brak dostępu do localStorage */ }
  if (saved && I18N.LANGS[saved]) return saved;
  const sys = (navigator.language || "pl").slice(0, 2).toLowerCase();
  return I18N.LANGS[sys] ? sys : I18N.fallback;
}

function fmt(text, params) {
  return text.replace(/\{(\w+)\}/g, (_, k) => (params && params[k] !== undefined ? params[k] : `{${k}}`));
}

// t("klucz", {param: wartość}); brak klucza w języku → język zapasowy → sam klucz (widać braki).
function t(key, params) {
  const d = I18N.dict[I18N.lang] || {};
  const text = d[key] ?? (I18N.dict[I18N.fallback] || {})[key] ?? key;
  return fmt(text, params);
}

// Surowa wartość klucza (np. tablica miesięcy); undefined, gdy brak także w języku zapasowym.
function tv(key) {
  const d = I18N.dict[I18N.lang] || {};
  return d[key] ?? (I18N.dict[I18N.fallback] || {})[key];
}

// Liczba mnoga: tn("people", 5) szuka people_one/_few/_many/_other.
function tn(key, n, params) {
  const cat = new Intl.PluralRules(I18N.lang).select(n);
  const d = I18N.dict[I18N.lang] || {};
  const k = d[`${key}_${cat}`] !== undefined ? `${key}_${cat}` : `${key}_other`;
  return t(k, { n, ...params });
}

function applyI18n(root = document) {
  document.documentElement.lang = I18N.lang;
  root.querySelectorAll("[data-i18n]").forEach((el) => { el.textContent = t(el.dataset.i18n); });
  root.querySelectorAll("[data-i18n-ph]").forEach((el) => { el.placeholder = t(el.dataset.i18nPh); });
  root.querySelectorAll("[data-i18n-title]").forEach((el) => { el.title = t(el.dataset.i18nTitle); });
}

function setLang(lang) {
  if (!I18N.LANGS[lang]) return;
  I18N.lang = lang;
  try { localStorage.setItem("genea.lang", lang); } catch { /* ignoruj */ }
  applyI18n();
}
