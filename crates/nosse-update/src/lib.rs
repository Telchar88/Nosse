// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Safe updates of Nosse and Nosse Foto.
//!
//! PRIORITY: data. The flow: (1) the release manifest `nosse.json` + podpis `nosse.json.sig` (ECDSA P-256, SHA-256, IEEE P1363),
//! checked with the public keys built into the program BEFORE anything from the manifest is used; (2) a ZIP package with a check of
//! the size and SHA-256 from the signed manifest; (3) the database backup is made by the application (not this library); (4) unpacking into
//! `wersje/<x>.tmp`, a content check, a move to `wersje/<x>`; the current version UNTOUCHED; (5) `stan.txt: pending=x`,
//! the launcher does the switch on the next start. An unconfirmed start → a rollback proposal.
//!
//! Installation layout (`Layout`): `<dir>/Nosse.exe`, `<dir>/NosseFoto.exe` (the launcher, the same file under two
//! names), `<dir>/stan.txt`, `<dir>/wersje/<x.y.z>/` = the full program (both applications + models). There is NO user data here.

pub mod install;
pub mod layout;
pub mod manifest;
#[cfg(feature = "net")]
pub mod service;
pub mod sig;
pub mod state;

pub use layout::{Layout, Program};
pub use manifest::Manifest;
pub use state::InstallState;

/// The GitHub repository (`owner/name`) holding the code and the releases. The ONLY place it is written down: the update
/// address below and the release tool (`nosse-publish`) are derived from it.
#[macro_export]
macro_rules! nosse_repo {
    () => {
        "Telchar88/Nosse"
    };
}

/// See [`nosse_repo!`].
pub const REPO: &str = nosse_repo!();

/// The address of the latest release manifest (`releases/latest` of [`REPO`]).
/// The name `nosse.json` is DIFFERENT from the version 1 manifest (`aktualizacja.json`), so that old programs do not see version 2 packages.
pub const DEFAULT_MANIFEST_URL: &str = concat!("https://github.com/", nosse_repo!(), "/releases/latest/download/nosse.json");

/// The product name in the release manifest (one package holds both applications — they share a version number).
pub const PRODUCT: &str = "Nosse";

/// Numeric comparison of "a.b.c" versions (missing parts = 0; garbage = 0).
pub fn cmp_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| -> Vec<u64> { s.trim().split('.').map(|p| p.trim().parse::<u64>().unwrap_or(0)).collect() };
    let (x, y) = (parse(a), parse(b));
    for i in 0..x.len().max(y.len()) {
        let o = x.get(i).copied().unwrap_or(0).cmp(&y.get(i).copied().unwrap_or(0));
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    std::cmp::Ordering::Equal
}

/// A valid version number: 2–4 numeric parts.
pub fn is_version(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    (2..=4).contains(&parts.len()) && parts.iter().all(|p| !p.is_empty() && p.len() <= 6 && p.chars().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering::*;

    #[test]
    fn wersje_porownywane_liczbowo() {
        assert_eq!(cmp_versions("2.0.10", "2.0.9"), Greater);
        assert_eq!(cmp_versions("2.0", "2.0.0"), Equal);
        assert_eq!(cmp_versions("1.0.69", "2.0.1"), Less);
        assert!(is_version("2.0.1") && !is_version("2.0.x") && !is_version("2") && !is_version("../2.0"));
    }
}
