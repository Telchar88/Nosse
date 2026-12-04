// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
"use strict";
// Multilingual support: the translations are the JSON files locales/<app>/<code>.json in the repository root; the program embeds
// them and hands them over through the "locales" command. English is the base language (it defines the keys and is the fallback).
// Adding a language = adding a JSON file there (see locales/README.md); nothing else changes. Scripts that need texts wait for I18N.ready.
// In HTML: data-i18n (text), data-i18n-ph (placeholder), data-i18n-title (tooltip).
// Plurals: keys ending in _one / _few / _many / _other (chosen through Intl.PluralRules), see tn().
window.I18N = {
  dict: {},
  lang: "en",
  LANGS: {}, // code → the language's own name (the "_name" entry of its file)
  fallback: "en",
  ready: null,
};

function detectLang() {
  let saved = null;
  try { saved = localStorage.getItem("genea.lang"); } catch { /* no access to localStorage */ }
  if (saved && I18N.LANGS[saved]) return saved;
  const sys = (navigator.language || I18N.fallback).slice(0, 2).toLowerCase();
  return I18N.LANGS[sys] ? sys : I18N.fallback;
}

// Loads the translations; the language is the saved one, else the system one, else English.
I18N.ready = (async () => {
  try {
    I18N.dict = JSON.parse(await window.__TAURI__.core.invoke("locales"));
    I18N.LANGS = Object.fromEntries(Object.entries(I18N.dict).map(([code, d]) => [code, d._name || code]));
    I18N.lang = detectLang();
  } catch (e) { console.error("translations failed to load", e); }
})();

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

// An error returned by a command: either {code, args} (translated with the key "err.<code>") or plain text from the system.
// String(e) and `${e}` give the translated text; e.code tells the code (null for plain text).
class BackendError extends Error {
  constructor(raw) {
    const coded = !!raw && typeof raw === "object" && typeof raw.code === "string";
    super(coded ? t("err." + raw.code, raw.args) : String(raw));
    this.code = coded ? raw.code : null;
    this.args = coded ? raw.args : {};
  }
  toString() { return this.message; }
}

function setLang(lang) {
  if (!I18N.LANGS[lang]) return;
  I18N.lang = lang;
  try { localStorage.setItem("genea.lang", lang); } catch { /* ignoruj */ }
  applyI18n();
}
