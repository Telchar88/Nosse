// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Multilingual support: dictionaries in i18n/<code>.js add themselves to window.I18N.dict[<code>].
// Adding a language = a new dictionary file + an entry in LANGS + a <script> in index.html.
// In HTML: data-i18n (text), data-i18n-ph (placeholder), data-i18n-title (tooltip).
// Plurals: keys ending in _one / _few / _many / _other (chosen through Intl.PluralRules), see tn().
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

// t("key", {param: value}); a key missing in the language → the fallback language → the key itself (gaps are visible).
function t(key, params) {
  const d = I18N.dict[I18N.lang] || {};
  const text = d[key] ?? (I18N.dict[I18N.fallback] || {})[key] ?? key;
  return fmt(text, params);
}

// The raw value of a key (e.g. an array of months); undefined when missing in the fallback language too.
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
