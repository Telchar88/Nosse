// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
// Nosse – release window. The password stays in the input field only (never stored); it is cleared when the window closes.
"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const q = (id) => document.getElementById(id);
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
let status = null;
let busy = false;

function log(text, cls) {
  const el = q("log");
  const atEnd = el.scrollTop + el.clientHeight >= el.scrollHeight - 30;
  const line = document.createElement("div");
  if (cls) line.className = cls;
  line.textContent = text;
  el.appendChild(line);
  if (atEnd) el.scrollTop = el.scrollHeight;
}

function setBusy(on, what) {
  busy = on;
  q("busy").textContent = on ? `trwa: ${what}…` : "";
  document.querySelectorAll("button[data-step], #btnUpload, #btnAll, #btnCheck").forEach((b) => (b.disabled = on));
}

async function refresh() {
  try {
    status = await invoke("status");
  } catch (e) {
    log(String(e), "err");
    return;
  }
  q("ver").textContent = status.version;
  q("tag").textContent = status.tag;
  q("repo").textContent = status.repo;
  q("notesPath").textContent = status.notes_path.split(/[\\/]/).pop();
  q("notes").textContent = status.notes || "(brak — kliknij „Edytuj listę zmian…”)";
  q("checks").innerHTML = status.checks
    .map((c) => `<li class="${c.ok ? "ok" : "no"}">${esc(c.label)}${c.detail ? `<span class="detail">${esc(c.detail)}</span>` : ""}</li>`)
    .join("");
}

function keyArgs(required) {
  const key = q("keyPath").value.trim();
  const password = q("password").value;
  if (required && !password) {
    q("password").focus();
    throw new Error("Wpisz hasło do klucza.");
  }
  return { key: key || null, password: password || null };
}

async function step(name, label, extra) {
  if (busy) return false;
  setBusy(true, label);
  log(`— ${label} —`, "step");
  const started = Date.now();
  try {
    await invoke("run_step", { step: name, key: null, password: null, confirmedTag: null, ...extra });
    log(`✓ ${label}: gotowe (${Math.round((Date.now() - started) / 1000)} s)`, "ok");
    return true;
  } catch (e) {
    log(`✗ ${label}: ${e}`, "err");
    return false;
  } finally {
    setBusy(false);
    await refresh();
  }
}

const LABELS = { programy: "Budowanie programów", instalator: "Budowanie instalatora", wydanie: "Przygotowanie i podpis wydania", sprawdz: "Kontrola opublikowanego wydania" };

document.querySelectorAll("button[data-step]").forEach((b) => {
  b.onclick = async () => {
    const name = b.dataset.step;
    let extra = {};
    try {
      if (b.hasAttribute("data-needs-key")) extra = keyArgs(true);
    } catch (e) {
      log(String(e.message), "err");
      return;
    }
    await step(name, LABELS[name], extra);
  };
});

q("btnAll").onclick = async () => {
  let extra;
  try {
    extra = keyArgs(true);
  } catch (e) {
    log(String(e.message), "err");
    return;
  }
  for (const name of ["programy", "instalator", "wydanie"]) {
    if (!(await step(name, LABELS[name], name === "wydanie" ? extra : {}))) {
      log("Przerwano — popraw błąd i uruchom ponownie.", "err");
      return;
    }
  }
};

q("btnCheck").onclick = async () => {
  let a;
  try {
    a = keyArgs(true);
  } catch (e) {
    q("keyInfo").innerHTML = `<span class="bad">${esc(e.message)}</span>`;
    return;
  }
  q("keyInfo").textContent = "Sprawdzam…";
  try {
    const id = await invoke("check_key", { path: a.key || "", password: a.password });
    q("keyInfo").innerHTML = `<span style="color:var(--accent)">✓ Hasło poprawne, klucz „${esc(id)}” jest wbudowany w programy.</span>`;
  } catch (e) {
    q("keyInfo").innerHTML = `<span class="bad">✗ ${esc(e)}</span>`;
  }
};

q("btnKey").onclick = async () => {
  const p = await window.__TAURI__.dialog.open({ title: "Klucz podpisu", filters: [{ name: "Klucz PEM", extensions: ["pem"] }] });
  if (p) q("keyPath").value = p;
};

q("btnNotes").onclick = () => invoke("open_notes").catch((e) => log(String(e), "err"));
q("btnFolder").onclick = () => status && invoke("open_folder", { path: status.release_dir }).catch((e) => log(String(e), "err"));
q("btnRefresh").onclick = refresh;
q("btnClear").onclick = () => (q("log").textContent = "");

// ---- upload: plan first, default answer "No"
q("btnUpload").onclick = async () => {
  if (busy) return;
  setBusy(true, "sprawdzanie planu wgrania");
  let plan;
  try {
    plan = await invoke("upload_plan");
  } catch (e) {
    log(`✗ Plan wgrania: ${e}`, "err");
    return;
  } finally {
    setBusy(false);
  }
  const mb = (n) => (n >= 1048576 ? (n / 1048576).toFixed(1) + " MB" : n >= 1024 ? (n / 1024).toFixed(1) + " KB" : n + " B");
  q("planBody").innerHTML = `
    <p>Repozytorium <b>${esc(plan.repo)}</b> (zalogowany: ${esc(plan.logged_in_as)})<br>
    Wydanie <b>${esc(plan.tag)}</b> „${esc(plan.title)}” —
    ${plan.release_exists ? '<span class="bad">JUŻ ISTNIEJE: pliki zostaną podmienione</span>' : "nowe, oznaczone jako najnowsze (Latest)"}</p>
    <table>${plan.files.map(([n, s]) => `<tr><td>${esc(n)}</td><td class="num">${mb(s)}</td></tr>`).join("")}</table>
    <p class="hint">Lista zmian: ${esc(plan.notes_path)}</p>`;
  const dlg = q("planDlg");
  const answer = await new Promise((res) => {
    q("planNo").onclick = () => res(false);
    q("planYes").onclick = () => res(true);
    dlg.oncancel = () => res(false);
    dlg.showModal();
    q("planNo").focus();
  });
  dlg.close();
  if (!answer) {
    log("Wgranie anulowane — nic nie wysłano.");
    return;
  }
  await step("wgraj", "Wgranie na GitHuba i kontrola", { confirmedTag: plan.tag });
};

window.addEventListener("beforeunload", () => (q("password").value = ""));

listen("log", (e) => log(e.payload));
invoke("default_key").then((k) => (q("keyPath").value = k));
refresh();
