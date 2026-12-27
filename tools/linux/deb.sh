#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 The authors of this project
#
# Builds the Debian/Ubuntu/Mint package dist-linux/nosse_<version>_<arch>.deb with Nosse and Nosse Foto.
#
#   bash tools/linux/deb.sh [options of build.sh, e.g. --fetch-model or --test]
#
# Build it on the OLDEST system it should run on: the package asks for the libraries of the system it was built on.
# Nothing here needs root. Description: docs/BUILD_LINUX.md

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
umask 022

say() { printf '\033[1m==> %s\033[0m\n' "$*"; }
die() { printf '\033[31mxx %s\033[0m\n' "$*" >&2; exit 1; }

for a in "$@"; do
  case "$a" in
    -h|--help) sed -n '5,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    --install|--check) die "$a belongs to build.sh; install the package with:  sudo apt install ./dist-linux/<package>.deb" ;;
  esac
done
for tool in dpkg-deb dpkg-shlibdeps strip gzip; do
  command -v "$tool" >/dev/null 2>&1 || die "Missing $tool (sudo apt install dpkg-dev binutils gzip)."
done

bash tools/linux/build.sh "$@"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(dpkg --print-architecture)"
MAINTAINER="Telchar88 <Telchar88@users.noreply.github.com>"
STAGE="dist-linux/Nosse-$VERSION"
for m in yunet_2023mar.onnx sface_2021dec.onnx; do
  [ -f "$STAGE/models/$m" ] || die "Missing models/$m - run:  bash tools/linux/deb.sh --fetch-model"
done

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
PKG="$WORK/nosse"
LIB="$PKG/usr/lib/nosse" DOC="$PKG/usr/share/doc/nosse"
mkdir -p "$PKG/DEBIAN" "$PKG/etc" "$LIB/models" "$PKG/usr/bin" "$PKG/usr/share/applications" "$PKG/usr/share/icons/hicolor/256x256/apps" "$DOC"

# ---------- programs ----------
# the programs look for models/ next to their real file, so the commands in /usr/bin are only links
for id in nosse nosse-foto; do
  install -m 755 "$STAGE/$id" "$LIB/$id"
  strip --strip-unneeded "$LIB/$id"
  ln -s "../lib/nosse/$id" "$PKG/usr/bin/$id"
  install -m 644 "$STAGE/$id.png" "$PKG/usr/share/icons/hicolor/256x256/apps/$id.png"
done
install -m 644 "$STAGE"/models/*.onnx "$LIB/models/"

# ---------- menu entries ----------
cat > "$PKG/usr/share/applications/nosse.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Nosse
GenericName=Genealogy
GenericName[pl]=Genealogia
GenericName[de]=Genealogie
Comment=Family trees with photos, scans and sources
Comment[pl]=Drzewa genealogiczne ze zdjęciami, skanami i źródłami
Comment[de]=Stammbäume mit Fotos, Scans und Quellen
Exec=nosse
Icon=nosse
Terminal=false
Categories=Office;
StartupWMClass=nosse
EOF
cat > "$PKG/usr/share/applications/nosse-foto.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Nosse Foto
GenericName=Photo Retouching
GenericName[pl]=Retusz zdjęć
GenericName[de]=Fotoretusche
Comment=Retouch old photos and mark the people in them
Comment[pl]=Retusz starych zdjęć i oznaczanie osób
Comment[de]=Alte Fotos retuschieren und Personen markieren
Exec=nosse-foto
Icon=nosse-foto
Terminal=false
Categories=Graphics;Photography;
StartupWMClass=nosse-foto
EOF

# ---------- updates together with the system ----------
# The package itself adds our repository, so after the first installation new versions come with `apt upgrade` and the system's update
# manager. As a configuration file it keeps the user's changes, e.g. switching the repository off. The key sits inside the entry and
# applies to this repository only. Without the public key (see apt-repo.sh --new-key) the package is built without updates.
KEY_FILE="${NOSSE_APT_KEY:-tools/linux/nosse-apt.asc}"
APT_URL="${NOSSE_APT_URL:-https://github.com/Telchar88/Nosse/releases/download/apt/}"
if [ -f "$KEY_FILE" ]; then
  mkdir -p "$PKG/etc/apt/sources.list.d"
  {
    echo "# Updates of Nosse and Nosse Foto. To switch them off, change to:  Enabled: no"
    printf 'Types: deb\nURIs: %s\nSuites: /\nArchitectures: %s\nEnabled: yes\nSigned-By:\n' "$APT_URL" "$ARCH"
    sed 's/^$/./; s/^/ /' "$KEY_FILE"
  } > "$PKG/etc/apt/sources.list.d/nosse.sources"
  echo /etc/apt/sources.list.d/nosse.sources > "$PKG/DEBIAN/conffiles"
else
  say "No $KEY_FILE - the package will not add the update repository."
fi

# ---------- documentation required in a package ----------
cat > "$DOC/copyright" <<'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Nosse
Source: https://github.com/Telchar88/Nosse

Files: *
Copyright: 2026 The authors of this project
License: GPL-3.0-or-later
 This program is free software: you can redistribute it and/or modify it under
 the terms of the GNU General Public License as published by the Free Software
 Foundation, either version 3 of the License, or (at your option) any later
 version.
 .
 On Debian systems the full text of the license is in
 /usr/share/common-licenses/GPL-3.
Comment:
 The Rust libraries built into the programs and their licenses are listed in
 /usr/share/doc/nosse/THIRD_PARTY_NOTICES.md.gz; the face recognition models
 (OpenCV Zoo) are described in /usr/share/doc/nosse/models.md.
EOF
gzip -9nc THIRD_PARTY_NOTICES.md > "$DOC/THIRD_PARTY_NOTICES.md.gz"
install -m 644 models/README.md "$DOC/models.md"
gzip -9nc > "$DOC/changelog.gz" <<EOF
nosse ($VERSION) stable; urgency=medium

  * Release notes: https://github.com/Telchar88/Nosse/releases

 -- $MAINTAINER  $(LC_ALL=C date -R)
EOF

# ---------- control ----------
# dpkg-shlibdeps reads the library packages from the programs themselves; it insists on a debian/control file
mkdir -p "$WORK/deps/debian"
printf 'Source: nosse\n\nPackage: nosse\nArchitecture: any\n' > "$WORK/deps/debian/control"
LIBS="$(cd "$WORK/deps" && dpkg-shlibdeps -O "$LIB/nosse" "$LIB/nosse-foto" | sed -n 's/^shlibs:Depends=//p')"
[ -n "$LIBS" ] || die "Cannot determine the libraries the programs need."

(cd "$PKG" && find usr etc -type f -print0 | LC_ALL=C sort -z | xargs -0 md5sum) > "$PKG/DEBIAN/md5sums"
# xdg-utils: opening files and links in the default program; the emoji font: a few buttons show a pictogram
cat > "$PKG/DEBIAN/control" <<EOF
Package: nosse
Version: $VERSION
Architecture: $ARCH
Maintainer: $MAINTAINER
Installed-Size: $(du -ks "$PKG/usr" | cut -f1)
Depends: $LIBS, xdg-utils
Recommends: fonts-noto-color-emoji
Section: misc
Priority: optional
Homepage: https://github.com/Telchar88/Nosse
Description: genealogy program with photo retouching
 Nosse keeps family trees together with photos, scans of records and their
 sources in a local database. The package also contains Nosse Foto, which
 retouches old photos and marks the people in them.
 .
 The data stays in the home directory; removing the package leaves it alone.
EOF

rmdir --ignore-fail-on-non-empty "$PKG/etc"

OUT="dist-linux/nosse_${VERSION}_${ARCH}.deb"
dpkg-deb --root-owner-group --build "$PKG" "$OUT" >/dev/null
say "Ready: $OUT ($(du -h "$OUT" | cut -f1))"
say "Install:  sudo apt install ./$OUT      Remove:  sudo apt purge nosse"
