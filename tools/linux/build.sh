#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 The authors of this project
#
# Builds Nosse and Nosse Foto on Linux from the directory that holds the sources (a git clone or a plain copy).
#
#   bash tools/linux/build.sh               check the system, build, stage the result in dist-linux/
#   bash tools/linux/build.sh --fetch-model download the face-recognition model (38 MB, SHA-256 is verified)
#   bash tools/linux/build.sh --test        also run the test suite
#   bash tools/linux/build.sh --install     also install for the current user (~/.local), with menu entries
#   bash tools/linux/build.sh --check       only check the prerequisites
#
# Nothing here needs root: missing system packages are only listed, with the command for your distribution.
# Description and troubleshooting: docs/BUILD_LINUX.md

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

FETCH_MODEL=0 RUN_TESTS=0 INSTALL=0 CHECK_ONLY=0
for a in "$@"; do
  case "$a" in
    --fetch-model) FETCH_MODEL=1 ;;
    --test) RUN_TESTS=1 ;;
    --install) INSTALL=1 ;;
    --check) CHECK_ONLY=1 ;;
    -h|--help) sed -n '5,14p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "Unknown option: $a (try --help)" >&2; exit 2 ;;
  esac
done

say()  { printf '\033[1m==> %s\033[0m\n' "$*"; }
warn() { printf '\033[33m!! %s\033[0m\n' "$*" >&2; }
die()  { printf '\033[31mxx %s\033[0m\n' "$*" >&2; exit 1; }

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[ -n "$VERSION" ] || die "Cannot read the version from Cargo.toml - is $ROOT the source directory?"
say "Nosse $VERSION, sources in $ROOT"

# ---------- 1. Rust ----------
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
if ! command -v cargo >/dev/null 2>&1; then
  die "Rust is not installed. Install it (no root needed) with:
     curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   then open a new terminal and run this script again."
fi
say "Rust: $(rustc --version)"

# ---------- 2. system packages ----------
# read os-release in a subshell: it defines VERSION too, which would overwrite Nosse's version used below
FAMILY="$( . /etc/os-release 2>/dev/null; echo "${ID:-unknown} ${ID_LIKE:-}" )"
install_hint() {
  case "$FAMILY" in
    *debian*|*ubuntu*|*mint*)
      echo "sudo apt update && sudo apt install build-essential pkg-config curl file libwebkit2gtk-4.1-dev libsoup-3.0-dev libgtk-3-dev libssl-dev librsvg2-dev libxdo-dev" ;;
    *fedora*|*rhel*|*centos*)
      echo "sudo dnf install gcc gcc-c++ make pkgconf-pkg-config curl file webkit2gtk4.1-devel libsoup3-devel gtk3-devel openssl-devel librsvg2-devel libxdo-devel" ;;
    *arch*|*manjaro*)
      echo "sudo pacman -S --needed base-devel curl file webkit2gtk-4.1 libsoup3 gtk3 openssl librsvg xdotool" ;;
    *suse*)
      echo "sudo zypper install gcc gcc-c++ make pkg-config curl file webkit2gtk3-devel libsoup3-devel gtk3-devel libopenssl-devel librsvg-devel xdotool-devel" ;;
    *) echo "install a C compiler, pkg-config and the development packages of: WebKitGTK 4.1, libsoup 3, GTK 3, OpenSSL, librsvg (see https://v2.tauri.app/start/prerequisites/#linux)" ;;
  esac
}

missing=()
command -v cc >/dev/null 2>&1 || command -v gcc >/dev/null 2>&1 || missing+=("a C compiler (gcc)")
command -v pkg-config >/dev/null 2>&1 || missing+=("pkg-config")
if command -v pkg-config >/dev/null 2>&1; then
  for lib in webkit2gtk-4.1 javascriptcoregtk-4.1 libsoup-3.0 gtk+-3.0; do
    pkg-config --exists "$lib" 2>/dev/null || missing+=("$lib")
  done
fi
if [ "${#missing[@]}" -gt 0 ]; then
  warn "Missing system components: ${missing[*]}"
  warn "On this system try:  $(install_hint)"
  die "Install them and run the script again."
fi
say "System packages: OK"

# ---------- 3. face-recognition models ----------
YUNET=models/yunet_2023mar.onnx
SFACE=models/sface_2021dec.onnx
# the authoritative checksum is in models/README.md; read it from there so the two cannot drift apart
SFACE_SHA="$(sed -n 's/.*sface_2021dec.onnx.*`\([0-9A-Fa-f]\{64\}\)`.*/\1/p' models/README.md | head -1 | tr 'A-F' 'a-f')"
[ -f "$YUNET" ] || warn "Missing $YUNET (it belongs to the sources; was the directory copied completely?)"
if [ "$FETCH_MODEL" = 1 ] && [ ! -f "$SFACE" ]; then
  say "Downloading the SFace model"
  URL="https://github.com/opencv/opencv_zoo/raw/main/models/face_recognition_sface/face_recognition_sface_2021dec.onnx"
  if command -v curl >/dev/null 2>&1; then curl -fL --retry 3 -o "$SFACE.part" "$URL"
  elif command -v wget >/dev/null 2>&1; then wget -O "$SFACE.part" "$URL"
  else die "Neither curl nor wget is available."; fi
  got="$(sha256sum "$SFACE.part" | cut -d' ' -f1)"
  if [ -n "$SFACE_SHA" ] && [ "$got" != "$SFACE_SHA" ]; then
    rm -f "$SFACE.part"; die "Checksum of the downloaded model differs (got $got, expected $SFACE_SHA) - file removed."
  fi
  mv "$SFACE.part" "$SFACE"
fi
if [ -f "$SFACE" ]; then
  if [ -n "$SFACE_SHA" ] && [ "$(sha256sum "$SFACE" | cut -d' ' -f1)" != "$SFACE_SHA" ]; then
    die "$SFACE does not match the checksum in models/README.md."
  fi
  say "Models: OK"
else
  warn "No $SFACE - Nosse Foto will work, but without recognizing faces. Add it with:  bash tools/linux/build.sh --fetch-model"
fi

[ "$CHECK_ONLY" = 1 ] && { say "Prerequisites checked."; exit 0; }

# ---------- 4. build ----------
LOCKED=()
[ -f Cargo.lock ] && LOCKED=(--locked)
if [ "$RUN_TESTS" = 1 ]; then
  say "Tests (this takes a few minutes the first time)"
  cargo test --workspace --exclude nosse-publish "${LOCKED[@]}"
fi
say "Building (release) - the first build takes 10-20 minutes"
cargo build --release "${LOCKED[@]}" -p nosse-app -p nosse-photo-app

# ---------- 5. stage ----------
OUT="$ROOT/dist-linux/Nosse-$VERSION"
rm -rf "$OUT"; mkdir -p "$OUT/models"
install -m 755 target/release/nosse-app "$OUT/nosse"
install -m 755 target/release/nosse-photo-app "$OUT/nosse-foto"
cp -f models/*.onnx "$OUT/models/" 2>/dev/null || true
install -m 644 crates/nosse-app/icons/icon.png "$OUT/nosse.png"
install -m 644 crates/nosse-photo-app/icons/icon.png "$OUT/nosse-foto.png"
echo "$VERSION" > "$OUT/wersja.txt"
say "Ready: $OUT"

# ---------- 6. optional installation for the current user ----------
if [ "$INSTALL" = 1 ]; then
  DEST="${XDG_DATA_HOME:-$HOME/.local/share}/nosse"
  BIN="$HOME/.local/bin"; APPS="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
  say "Installing to $DEST"
  rm -rf "$DEST"; mkdir -p "$DEST" "$BIN" "$APPS"
  cp -r "$OUT"/. "$DEST"/
  ln -sf "$DEST/nosse" "$BIN/nosse"
  ln -sf "$DEST/nosse-foto" "$BIN/nosse-foto"
  for pair in "nosse:Nosse:Genealogy" "nosse-foto:Nosse Foto:Photo retouching"; do
    IFS=: read -r id name comment <<<"$pair"
    cat > "$APPS/$id.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$name
Comment=$comment
Exec=$DEST/$id
Icon=$DEST/$id.png
Terminal=false
Categories=Office;Graphics;
EOF
  done
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" 2>/dev/null || true
  say "Installed. Start from the application menu, or run: nosse / nosse-foto (make sure ~/.local/bin is in PATH)."
  say "Uninstall: rm -rf '$DEST' '$BIN/nosse' '$BIN/nosse-foto' '$APPS/nosse.desktop' '$APPS/nosse-foto.desktop'  (your data is not touched)"
fi
