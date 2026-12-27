// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The Linux part of a release: the `.deb` package and the signed APT repository.
//!
//! Both are made in WSL by the scripts from `tools/linux/`; the private key of the repository lives there, in GnuPG of the
//! building account. The repository is published in one permanent GitHub release with the tag [`APT_TAG`], a pre-release, so that
//! it never becomes "Latest" (that one is read by the Windows programs). Its address is built into every package.
//!
//! Another machine: the variables `NOSSE_WSL_DISTRO`, `NOSSE_WSL_USER` and `NOSSE_WSL_DIR` (a clone of the project in the home
//! directory) replace the defaults.

use std::path::{Path, PathBuf};
use std::process::Command;

use nosse_update::REPO;
use serde::Serialize;

use crate::{
    e2, e3, gh, gh_capture, hash_file, mtime, release_dir, release_files, remote_size, run_logged, run_with_input, workspace_version, Log,
    Res,
};

/// The tag of the permanent release that holds the repository.
pub const APT_TAG: &str = "apt";
/// The files of the repository besides the package, in the order of uploading: `InRelease` (the one `apt` reads first) at the end.
pub const INDEX_FILES: [&str; 5] = ["Packages", "Packages.gz", "Release", "Release.gpg", "InRelease"];

pub fn deb_name(ver: &str) -> String {
    format!("nosse_{ver}_amd64.deb")
}
/// The package copied from WSL.
pub fn deb_path(root: &Path, ver: &str) -> PathBuf {
    root.join("dist-linux").join(deb_name(ver))
}
/// The signed repository, kept inside the release directory of its version.
pub fn repository_dir(root: &Path, ver: &str) -> PathBuf {
    release_dir(root, ver).join("apt")
}
/// The address built into the packages (`tools/linux/deb.sh`).
pub fn repository_url() -> String {
    format!("https://github.com/{REPO}/releases/download/{APT_TAG}/")
}

/// Is there a package of this version, built after the version was last changed?
pub fn deb_ready(root: &Path, ver: &str) -> bool {
    matches!((mtime(&deb_path(root, ver)), mtime(&root.join("Cargo.toml"))), (Some(d), Some(s)) if d >= s)
}

/// Does this release include Linux? (decided when the release was prepared)
pub fn included(root: &Path, ver: &str) -> bool {
    release_dir(root, ver).join(deb_name(ver)).is_file()
}

// ----------------------------------------------------------------------------------------------------------------- WSL

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.into())
}

/// A bash script in WSL under the building account; `args` become `$1`, `$2`…
fn wsl(script: &str, args: &[&str]) -> Command {
    let mut c = Command::new("wsl.exe");
    c.env("WSL_UTF8", "1"); // otherwise wsl.exe reports its own errors in UTF-16
    c.args(["-d", &setting("NOSSE_WSL_DISTRO", "Ubuntu-24.04"), "-u", &setting("NOSSE_WSL_USER", "nosse"), "--cd", "/"]);
    c.args(["--exec", "bash", "-lc", script, "nosse-publish"]).args(args);
    c
}

const BUILD: &str = r#"set -euo pipefail
commit=$1; version=$2; src=$(wslpath -a "$3"); cd "$HOME/$4"
if [ -n "$(git status --porcelain)" ]; then echo "Katalog $PWD w WSL ma niezatwierdzone zmiany."; exit 2; fi
git fetch --quiet "$src" HEAD
if [ "$(git rev-parse FETCH_HEAD)" != "$commit" ]; then echo "Projekt zmienił się w trakcie budowania."; exit 2; fi
git merge --quiet --ff-only FETCH_HEAD
bash tools/linux/deb.sh
deb="dist-linux/nosse_${version}_amd64.deb"
mkdir -p "$src/dist-linux"
cp "$deb" "$src/$deb.part"
mv -f "$src/$deb.part" "$src/$deb"
"#;

/// `git` in the project directory, trimmed output.
pub(crate) fn git(root: &Path, args: &[&str]) -> Res<String> {
    let mut c = Command::new("git");
    c.current_dir(root).args(args);
    crate::no_window(&mut c);
    let o = c.output().map_err(|e| e2(format!("git: {e}")))?;
    if !o.status.success() {
        return Err(e2(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim())));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Builds the package in WSL from the last commit and copies it to `dist-linux/`.
pub fn build_package(root: &Path, log: Log) -> Res<PathBuf> {
    let ver = workspace_version(root).ok_or_else(|| e2("Brak wersji w Cargo.toml."))?;
    // the package is built from a commit, the Windows programs from the files: they must be the same thing
    if !git(root, &["status", "--porcelain"])?.is_empty() {
        return Err(e2("Projekt ma niezatwierdzone zmiany (git) — pakiet Linuksa powstałby z innych źródeł niż programy Windows."));
    }
    let commit = git(root, &["rev-parse", "HEAD"])?;
    log(&format!("Budowanie pakietu {} w WSL (commit {})…", deb_name(&ver), &commit[..7.min(commit.len())]));
    let dir = setting("NOSSE_WSL_DIR", "Nosse");
    run_logged(wsl(BUILD, &[&commit, &ver, &root.display().to_string(), &dir]), log)?;
    let deb = deb_path(root, &ver);
    if !deb_ready(root, &ver) {
        return Err(e2(format!("Budowanie nie utworzyło {}", deb.display())));
    }
    log(&format!("Gotowe: {}", deb.display()));
    Ok(deb)
}

const APT_REPO: &str = r#"script=$(wslpath -a "$1") || exit 2; shift
if [ $# -gt 1 ]; then set -- "$1" "$(wslpath -a "$2")"; fi
exec bash "$script" --password-stdin "$@"
"#;

fn apt_repo(root: &Path, args: &[&str], password: &str, log: Log) -> Res<()> {
    if password.is_empty() {
        return Err(e3("Wpisz hasło do klucza repozytorium Linuksa."));
    }
    let script = root.join("tools").join("linux").join("apt-repo.sh").display().to_string();
    let args: Vec<&str> = std::iter::once(script.as_str()).chain(args.iter().copied()).collect();
    // the password goes through standard input only: never on a command line, in a variable or in a file
    match run_with_input(wsl(APT_REPO, &args), Some(password), log)? {
        0 => Ok(()),
        3 => Err(e3("Złe hasło do klucza repozytorium Linuksa.")),
        n => Err(e2(format!("Skrypt repozytorium zakończył się błędem ({n})."))),
    }
}

/// Checks the password of the repository key (the key itself is in WSL).
pub fn check_password(root: &Path, password: &str) -> Res<()> {
    let last = std::sync::Mutex::new(String::new());
    let log = |s: &str| *last.lock().unwrap() = s.to_string();
    apt_repo(root, &["--check-key"], password, &log).map_err(|mut e| {
        if e.code != 3 {
            e.message = format!("{} {}", e.message, last.lock().unwrap());
        }
        e
    })
}

/// Makes the signed repository of the package that is already in the release directory.
pub fn sign_repository(root: &Path, password: &str, log: Log) -> Res<PathBuf> {
    let ver = workspace_version(root).ok_or_else(|| e2("Brak wersji w Cargo.toml."))?;
    let deb = release_dir(root, &ver).join(deb_name(&ver));
    if !deb.is_file() {
        return Err(e2("W katalogu wydania nie ma pakietu Linuksa — przygotuj wydanie razem z nim."));
    }
    let out = repository_dir(root, &ver);
    if out.exists() {
        std::fs::remove_dir_all(&out).map_err(|e| e2(format!("{}: {e}", out.display())))?;
    }
    log("Repozytorium APT: spis pakietów i podpis…");
    apt_repo(root, &["--", &deb.display().to_string()], password, log)?;
    let made = root.join("dist-linux").join("apt");
    std::fs::create_dir_all(&out).map_err(|e| e2(e.to_string()))?;
    for (n, _) in release_files(&made)? {
        std::fs::copy(made.join(&n), out.join(&n)).map_err(|e| e2(format!("{n}: {e}")))?;
    }
    check_repository(root, &ver)?;
    log(&format!("Gotowe: {}", out.display()));
    Ok(out)
}

/// The repository is complete and lists exactly the package of this release.
pub fn check_repository(root: &Path, ver: &str) -> Res<()> {
    let (dir, name) = (repository_dir(root, ver), deb_name(ver));
    if let Some(m) = INDEX_FILES.iter().copied().chain([name.as_str()]).find(|f| !dir.join(f).is_file()) {
        return Err(e2(format!("Repozytorium Linuksa nie jest gotowe (brak {m}) — przygotuj i podpisz wydanie ponownie.")));
    }
    let list = std::fs::read_to_string(dir.join("Packages")).map_err(|e| e2(e.to_string()))?;
    let field = |f: &str| list.lines().find_map(|l| l.strip_prefix(f)).map(str::trim).unwrap_or_default().to_string();
    let sha = |p: PathBuf| hash_file(&p).map(|h| h.1).map_err(|e| e2(format!("{}: {e}", p.display())));
    let (listed, in_repo, in_release) = (field("SHA256:"), sha(dir.join(&name))?, sha(release_dir(root, ver).join(&name))?);
    if field("Version:") != ver || field("Filename:") != name || !listed.eq_ignore_ascii_case(&in_repo) || in_repo != in_release {
        return Err(e2("Spis repozytorium Linuksa nie pasuje do pakietu z wydania — przygotuj i podpisz wydanie ponownie."));
    }
    Ok(())
}

// --------------------------------------------------------------------------------------------------------------- GitHub

/// The Linux part of the upload plan.
#[derive(Debug, Clone, Serialize)]
pub struct RepositoryPlan {
    pub tag: String,
    pub files: Vec<(String, u64)>,
    pub release_exists: bool,
}

/// `None` = this release was prepared without Linux.
pub(crate) fn plan(root: &Path, ver: &str) -> Res<Option<RepositoryPlan>> {
    if !included(root, ver) {
        return Ok(None);
    }
    check_repository(root, ver)?;
    let release_exists = gh_capture(&["release", "view", APT_TAG, "--repo", REPO, "--json", "tagName"])?.is_some();
    Ok(Some(RepositoryPlan { tag: APT_TAG.into(), files: release_files(&repository_dir(root, ver))?, release_exists }))
}

/// What goes out, step by step (`gh` sends the files of one call at the same time): first the package, then the index, and
/// `InRelease` last — so the index never points to a package that is not there yet.
fn upload_order(ver: &str) -> [Vec<String>; 3] {
    let (last, index) = INDEX_FILES.split_last().expect("INDEX_FILES");
    [vec![deb_name(ver)], index.iter().map(|s| s.to_string()).collect(), vec![last.to_string()]]
}

pub(crate) fn upload(root: &Path, ver: &str, plan: &RepositoryPlan, log: Log) -> Res<()> {
    check_repository(root, ver)?;
    let dir = repository_dir(root, ver);
    if !plan.release_exists {
        log(&format!("Tworzę stałe wydanie „{APT_TAG}” na repozytorium Linuksa…"));
        let mut c = gh()?;
        c.args([
            "release",
            "create",
            APT_TAG,
            "--repo",
            REPO,
            "--prerelease",
            "--title",
            "APT repository (Ubuntu, Debian, Mint)",
            "--notes",
        ]);
        c.arg(
            "Files read by the system's package manager. Do not download them by hand: \
             install the .deb package from the latest release, updates then come with the system.",
        );
        run_logged(c, log)?;
    }
    for files in upload_order(ver) {
        log(&format!("  {}", files.join(", ")));
        let mut c = gh()?;
        c.args(["release", "upload", APT_TAG, "--repo", REPO, "--clobber"]).args(files.iter().map(|f| dir.join(f)));
        run_logged(c, log)?;
    }
    Ok(())
}

/// What the server really serves to `apt`: the index files byte for byte, the package by size (its SHA-256 is in the index).
pub(crate) fn verify_published(root: &Path, ver: &str, base_url: &str, log: Log) -> Res<()> {
    check_repository(root, ver)?;
    let dir = repository_dir(root, ver);
    log(&format!("Repozytorium Linuksa z {base_url} …"));
    for f in INDEX_FILES {
        let local = std::fs::read(dir.join(f)).map_err(|e| e2(format!("{f}: {e}")))?;
        let url = format!("{base_url}{f}");
        let resp = ureq::get(&url).timeout(std::time::Duration::from_secs(60)).call().map_err(|e| e2(format!("{url}: {e}")))?;
        let mut got = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(resp.into_reader(), 1 << 20), &mut got)
            .map_err(|e| e2(format!("{url}: {e}")))?;
        if got != local {
            return Err(e2(format!("{f}: serwer podaje inną treść niż lokalna.")));
        }
        log(&format!("  {f}: zgodny"));
    }
    let name = deb_name(ver);
    let (got, want) = (remote_size(&format!("{base_url}{name}"))?, std::fs::metadata(dir.join(&name)).map(|m| m.len()).unwrap_or(0));
    if got != want {
        return Err(e2(format!("{name}: na serwerze {got} B, lokalnie {want} B.")));
    }
    log(&format!("  {name}: {got} B — zgodny"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    /// A release directory with a package and a repository that lists it.
    fn release() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("Cargo.toml"), "[workspace.package]\nversion = \"2.1.0\"\n").unwrap();
        let dir = repository_dir(t.path(), "2.1.0");
        std::fs::create_dir_all(&dir).unwrap();
        let deb = deb_name("2.1.0");
        for d in [release_dir(t.path(), "2.1.0"), dir.clone()] {
            std::fs::write(d.join(&deb), b"paczka").unwrap();
        }
        for f in INDEX_FILES {
            std::fs::write(dir.join(f), f).unwrap();
        }
        let sha = hash_file(&dir.join(&deb)).unwrap().1.to_lowercase();
        std::fs::write(dir.join("Packages"), format!("Package: nosse\nVersion: 2.1.0\nFilename: {deb}\nSHA256: {sha}\n")).unwrap();
        t
    }

    #[test]
    fn adres_i_kolejnosc_wysylania() {
        let [first, middle, last] = upload_order("2.1.0");
        assert_eq!(first, ["nosse_2.1.0_amd64.deb"]);
        assert_eq!(middle, ["Packages", "Packages.gz", "Release", "Release.gpg"]);
        assert_eq!(last, ["InRelease"]);
        let deb_sh = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/linux/deb.sh")).unwrap();
        assert!(deb_sh.contains(&repository_url()), "adres wbudowany w pakiety");
    }

    #[test]
    fn spis_musi_pasowac_do_pakietu() {
        let t = release();
        check_repository(t.path(), "2.1.0").unwrap();
        std::fs::write(release_dir(t.path(), "2.1.0").join(deb_name("2.1.0")), b"inna").unwrap();
        assert!(check_repository(t.path(), "2.1.0").unwrap_err().message.contains("nie pasuje"));
        std::fs::remove_file(repository_dir(t.path(), "2.1.0").join("InRelease")).unwrap();
        assert!(check_repository(t.path(), "2.1.0").unwrap_err().message.contains("InRelease"));
    }

    #[test]
    fn kontrola_tego_co_podaje_serwer() {
        let t = release();
        let dir = repository_dir(t.path(), "2.1.0");
        let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", srv.local_addr().unwrap());
        std::thread::spawn(move || {
            for s in srv.incoming() {
                let mut s = s.unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                let mut l = String::new();
                while r.read_line(&mut l).unwrap() > 2 {
                    l.clear();
                }
                let mut w = first.split_whitespace();
                let (head, name) = (w.next() == Some("HEAD"), w.next().unwrap().trim_start_matches('/').to_string());
                let body = std::fs::read(dir.join(name)).unwrap();
                write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                if !head {
                    s.write_all(&body).unwrap();
                }
            }
        });
        verify_published(t.path(), "2.1.0", &url, &|_| {}).unwrap();
        // another machine has a different signature than the one being served
        let other = release();
        std::fs::write(repository_dir(other.path(), "2.1.0").join("InRelease"), "nowy podpis").unwrap();
        let e = verify_published(other.path(), "2.1.0", &url, &|_| {}).unwrap_err();
        assert!(e.message.contains("InRelease"), "{e}");
    }
}
