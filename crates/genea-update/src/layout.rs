// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The installation directory layout and the launcher's decisions (pure functions — testable without running anything).

use std::path::{Path, PathBuf};

use crate::state::InstallState;
use crate::{cmp_versions, is_version};

pub const VERSIONS_DIR: &str = "wersje";
/// A file in the package holding the version number — a check that what the manifest announced was unpacked.
pub const VERSION_FILE: &str = "wersja.txt";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Genea,
    Foto,
}

impl Program {
    /// The program file in a version directory.
    pub fn exe(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Program::Genea, true) => "genea-app.exe",
            (Program::Foto, true) => "genea-photo-app.exe",
            (Program::Genea, false) => "genea-app",
            (Program::Foto, false) => "genea-photo-app",
        }
    }
    /// The launcher in the installation directory (the one the shortcuts point to).
    pub fn launcher(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Program::Genea, true) => "Genea.exe",
            (Program::Foto, true) => "GeneaFoto.exe",
            (Program::Genea, false) => "genea",
            (Program::Foto, false) => "genea-foto",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Program::Genea => "Genea",
            Program::Foto => "Genea Foto",
        }
    }
    /// The launcher recognizes who it is by its OWN file name (the same file copied under two names).
    pub fn from_launcher_name(name: &str) -> Program {
        if name.to_lowercase().contains("foto") {
            Program::Foto
        } else {
            Program::Genea
        }
    }
    pub const ALL: [Program; 2] = [Program::Genea, Program::Foto];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    pub fn versions(&self) -> PathBuf {
        self.root.join(VERSIONS_DIR)
    }
    pub fn version_dir(&self, v: &str) -> PathBuf {
        self.versions().join(v)
    }
    pub fn exe_of(&self, v: &str, p: Program) -> PathBuf {
        self.version_dir(v).join(p.exe())
    }
    pub fn launcher(&self, p: Program) -> PathBuf {
        self.root.join(p.launcher())
    }
    pub fn state(&self) -> InstallState {
        InstallState::load(&self.root)
    }

    /// The installation a given program file runs from: `<dir>/wersje/<x>/<program>` + the launcher in `<dir>`.
    /// Running from outside this layout (e.g. `target/release`) = None: checking for updates works, installing does not.
    pub fn from_exe(exe: &Path) -> Option<Layout> {
        let vdir = exe.parent()?;
        let version = vdir.file_name()?.to_str()?;
        let versions = vdir.parent()?;
        if !is_version(version) || !versions.file_name()?.to_str()?.eq_ignore_ascii_case(VERSIONS_DIR) {
            return None;
        }
        let root = versions.parent()?;
        let has_launcher = Program::ALL.iter().any(|p| root.join(p.launcher()).is_file());
        (has_launcher || root.join(crate::state::FILE).is_file()).then(|| Layout { root: root.to_path_buf() })
    }

    pub fn current() -> Option<Layout> {
        Layout::from_exe(&std::env::current_exe().ok()?)
    }

    /// Wersje obecne w `wersje/` (z oboma programami), od najnowszej.
    pub fn installed(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.versions())
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| e.file_name().to_str().map(String::from))
                    .filter(|n| is_version(n))
                    .filter(|n| self.exe_of(n, Program::Genea).is_file())
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by(|a, b| cmp_versions(b, a));
        v
    }
}

/// What the launcher is to do (the result of the pure function `plan_launch`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    pub state: InstallState,
    /// Ask: "the previous start of version X failed — go back to Y?".
    pub ask_rollback: Option<(String, String)>,
}

/// Launcher step 1: repairing the state (missing/nonexistent version) and switching to the pending version.
/// `present(v)` = whether version `v` is complete on disk; `newest` = the newest one present (when the state points at a nonexistent one).
pub fn plan_launch(mut st: InstallState, present: impl Fn(&str) -> bool, newest: Option<String>) -> LaunchPlan {
    if st.current.is_empty() || !present(&st.current) {
        st.current = newest.unwrap_or_default();
    }
    if !st.pending.is_empty() {
        if present(&st.pending) && st.pending != st.current {
            st.previous = std::mem::take(&mut st.current);
            st.current = st.pending.clone();
            st.confirmed = false;
            st.attempts = 0;
        }
        st.pending.clear();
    }
    let ask = (!st.confirmed && st.attempts >= 1 && !st.previous.is_empty() && present(&st.previous))
        .then(|| (st.current.clone(), st.previous.clone()));
    LaunchPlan { state: st, ask_rollback: ask }
}

/// Step 2: the user's answer to the rollback question. Returns the version rolled back from (to pass on to the program).
pub fn apply_rollback(st: &mut InstallState, go_back: bool) -> Option<String> {
    if !go_back {
        return None;
    }
    let from = std::mem::take(&mut st.current);
    if !st.rejected.contains(&from) {
        st.rejected.push(from.clone());
    }
    st.current = std::mem::take(&mut st.previous);
    st.confirmed = true;
    st.attempts = 0;
    Some(from)
}

/// Step 3: right before launching — we count an attempt until the version confirms its start.
pub fn count_attempt(st: &mut InstallState) {
    if !st.confirmed {
        st.attempts += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(cur: &str, prev: &str, pend: &str, confirmed: bool, attempts: u32) -> InstallState {
        InstallState { current: cur.into(), previous: prev.into(), pending: pend.into(), confirmed, attempts, rejected: vec![] }
    }

    #[test]
    fn rozpoznanie_ukladu_instalacji() {
        let d = tempfile::tempdir().unwrap();
        let v = d.path().join("wersje").join("2.0.1");
        std::fs::create_dir_all(&v).unwrap();
        std::fs::write(v.join(Program::Genea.exe()), b"x").unwrap();
        assert!(Layout::from_exe(&v.join(Program::Genea.exe())).is_none(), "bez programu startowego i stanu to nie instalacja");
        std::fs::write(d.path().join(Program::Genea.launcher()), b"x").unwrap();
        let l = Layout::from_exe(&v.join(Program::Genea.exe())).unwrap();
        assert_eq!(l.root, d.path());
        assert_eq!(l.installed(), vec!["2.0.1".to_string()]);
        assert!(Layout::from_exe(&d.path().join("target").join("release").join("genea-app.exe")).is_none());
    }

    #[test]
    fn oczekujaca_wersja_jest_wlaczana_i_liczone_sa_proby() {
        let present = |v: &str| v == "2.0.1" || v == "2.0.2";
        let p = plan_launch(st("2.0.1", "", "2.0.2", true, 0), present, Some("2.0.2".into()));
        assert_eq!(p.state, st("2.0.2", "2.0.1", "", false, 0));
        assert!(p.ask_rollback.is_none(), "pierwszy start nowej wersji — bez pytania");
        let mut s = p.state;
        count_attempt(&mut s);
        // the new version did not reach the window → a question at the next start
        let p2 = plan_launch(s, present, Some("2.0.2".into()));
        assert_eq!(p2.ask_rollback, Some(("2.0.2".into(), "2.0.1".into())));
        let mut s2 = p2.state;
        assert_eq!(apply_rollback(&mut s2, true).as_deref(), Some("2.0.2"));
        assert_eq!(
            (s2.current.as_str(), s2.previous.as_str(), s2.confirmed, s2.rejected.clone()),
            ("2.0.1", "", true, vec!["2.0.2".to_string()])
        );
        count_attempt(&mut s2);
        assert_eq!(s2.attempts, 0, "potwierdzona wersja nie liczy prób");
    }

    #[test]
    fn brak_stanu_albo_zla_wersja_bierze_najnowsza_obecna() {
        let p = plan_launch(InstallState::default(), |v| v == "2.0.3", Some("2.0.3".into()));
        assert_eq!(p.state.current, "2.0.3");
        let p = plan_launch(st("2.0.9", "", "2.0.8", true, 0), |v| v == "2.0.3", Some("2.0.3".into()));
        assert_eq!((p.state.current.as_str(), p.state.pending.as_str()), ("2.0.3", ""), "niekompletna oczekująca jest pomijana");
    }

    #[test]
    fn nazwa_programu_startowego() {
        assert_eq!(Program::from_launcher_name("GeneaFoto.exe"), Program::Foto);
        assert_eq!(Program::from_launcher_name("Genea.exe"), Program::Genea);
    }
}
