#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 The authors of this project
#
# Builds the signed APT repository dist-linux/apt/ from the .deb packages. Nothing is uploaded.
#
#   bash tools/linux/apt-repo.sh --new-key           once: creates the signing key (asks for a password) and its public part
#   bash tools/linux/apt-repo.sh --check-key         only checks that the key works and the password is right
#   bash tools/linux/apt-repo.sh [package.deb ...]   the repository; by default the package of the version in Cargo.toml
#
# --password-stdin as the first option: the password of the key is the first line of the standard input (the publishing window does
# this); without it GnuPG asks. A wrong password ends with the code 3.
#
# The repository is one flat directory, so any file hosting will do. Description: docs/BUILD_LINUX.md

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
umask 022

say() { printf '\033[1m==> %s\033[0m\n' "$*"; }
die() { printf '\033[31mxx %s\033[0m\n' "$*" >&2; exit 1; }

# the public key built into the packages; the private one stays in the owner's GnuPG directory
KEY_FILE="${NOSSE_APT_KEY:-$ROOT/tools/linux/nosse-apt.asc}"
KEY_NAME="Nosse APT repository <Telchar88@users.noreply.github.com>"
OUT="$ROOT/dist-linux/apt"

for tool in gpg gpgv apt-ftparchive dpkg-deb gzip; do
  command -v "$tool" >/dev/null 2>&1 || die "Missing $tool (sudo apt install gnupg gpgv apt-utils dpkg)."
done
[ -t 0 ] && export GPG_TTY="$(tty)"

WORK="$(mktemp -d)"
PASSWORD=""
forget() { gpg-connect-agent reloadagent /bye >/dev/null 2>&1 || true; }  # drops the passwords the agent remembers
finish() { rm -rf "$WORK"; [ -z "$PASSWORD" ] || forget; }
trap finish EXIT
if [ "${1:-}" = --password-stdin ]; then
  shift
  IFS= read -r PASSWORD || true
  [ -n "$PASSWORD" ] || die "No password on the standard input."
  forget  # a remembered password would hide a wrong one
fi
# signs with the key $FPR; printf is a shell builtin, so the password shows up neither in the process list nor in a file
sign() {
  if [ -n "$PASSWORD" ]; then
    gpg --batch --yes --pinentry-mode loopback --passphrase-fd 3 --local-user "$FPR!" "$@" 3< <(printf '%s' "$PASSWORD")
  else
    gpg --local-user "$FPR!" "$@"
  fi
}

case "${1:-}" in
  -h|--help) sed -n '5,14p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
  --new-key)
    [ ! -e "$KEY_FILE" ] || die "$KEY_FILE already exists. Installed programs trust that key; a new one would cut them off from updates."
    ! gpg --list-secret-keys "=$KEY_NAME" >/dev/null 2>&1 || die "GnuPG already has a private key named \"$KEY_NAME\"."
    gpg --quick-generate-key "$KEY_NAME" ed25519 sign never
    gpg --armor --export-options export-minimal --export "=$KEY_NAME" > "$KEY_FILE.tmp"
    mv "$KEY_FILE.tmp" "$KEY_FILE"
    say "Public key: $KEY_FILE (commit it; deb.sh builds it into the package)"
    say "Now back up the PRIVATE key outside this computer; without it installed programs cannot be updated:"
    echo "    gpg --armor --export-secret-keys '=$KEY_NAME' > nosse-apt-private.asc"
    exit 0 ;;
  --check-key) CHECK=1; shift ;;
  --) shift ;;
  -*) die "Unknown option $1 (see --help)." ;;
esac

[ -f "$KEY_FILE" ] || die "No $KEY_FILE - create the key first:  bash tools/linux/apt-repo.sh --new-key"
gpg --dearmor < "$KEY_FILE" > "$WORK/key.gpg"
FPR="$(gpg --show-keys --with-colons "$KEY_FILE" | sed -n 's/^fpr:*\([0-9A-F]*\):.*/\1/p' | head -1)"
gpg --list-secret-keys "$FPR" >/dev/null 2>&1 || die "This account does not have the private part of the key $FPR."
if ! echo test | sign --detach-sign > "$WORK/test.sig" 2> "$WORK/error"; then
  sed 's/^/   /' "$WORK/error" >&2
  if grep -qi 'bad passphrase' "$WORK/error"; then exit 3; fi
  die "Cannot sign with the key $FPR."
fi
[ -z "${CHECK:-}" ] || { say "The key $FPR works."; exit 0; }

if [ $# -eq 0 ]; then
  VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
  set -- "$ROOT/dist-linux/nosse_${VERSION}_$(dpkg --print-architecture).deb"
fi

# ---------- packages ----------
REPO="$WORK/apt"
mkdir "$REPO"
for deb in "$@"; do
  [ -f "$deb" ] || die "No $deb - build it first:  bash tools/linux/deb.sh"
  [ "$(dpkg-deb -f "$deb" Package)" = nosse ] || die "$deb is not a Nosse package."
  name="nosse_$(dpkg-deb -f "$deb" Version)_$(dpkg-deb -f "$deb" Architecture).deb"
  [ ! -e "$REPO/$name" ] || die "Two packages with the same version: $name"
  # A package built before the key existed would install, but would never see the next version.
  dpkg-deb --fsys-tarfile "$deb" > "$WORK/fs.tar"
  tar -xOf "$WORK/fs.tar" ./etc/apt/sources.list.d/nosse.sources > "$WORK/nosse.sources" 2>/dev/null \
    || die "$deb does not contain the repository entry - build it again with deb.sh."
  sed -n '/BEGIN PGP/,/END PGP/p' "$WORK/nosse.sources" | sed 's/^ //; s/^\.$//' | gpg --dearmor > "$WORK/inside.gpg"
  cmp -s "$WORK/inside.gpg" "$WORK/key.gpg" || die "$deb trusts a different key than $KEY_FILE."
  cp "$deb" "$REPO/$name"
done

# ---------- indexes and signature ----------
cd "$REPO"
apt-ftparchive packages . | sed 's|^Filename: \./|Filename: |' > Packages
gzip -9nk Packages
ARCHS="$(sed -n 's/^Architecture: //p' Packages | sort -u | tr '\n' ' ')"
apt-ftparchive -o APT::FTPArchive::Release::Origin=Nosse -o APT::FTPArchive::Release::Label=Nosse \
  -o APT::FTPArchive::Release::Suite=stable -o "APT::FTPArchive::Release::Architectures=${ARCHS% }" \
  -o APT::FTPArchive::Release::Description="Nosse and Nosse Foto" release . > "$WORK/Release"
mv "$WORK/Release" Release
sign --clearsign --digest-algo SHA512 --output InRelease Release
sign --armor --detach-sign --digest-algo SHA512 --output Release.gpg Release
gpgv --quiet --keyring "$WORK/key.gpg" InRelease 2>/dev/null || die "The signature does not verify."
gpgv --quiet --keyring "$WORK/key.gpg" Release.gpg Release 2>/dev/null || die "The signature does not verify."

rm -rf "$OUT"
mkdir -p "$(dirname "$OUT")"
cp -r "$REPO" "$OUT"  # not mv: on a Windows disk (WSL) it complains about permissions
say "Ready: $OUT"
ls -l "$OUT" | sed 1d
