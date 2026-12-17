#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Lower Willis on a Linux gate (eastGate, biomeGate).
# Northgate is Windows: scripts/install.ps1.
#
# Build Gaia IDE as one file and put it on this device for this user:
#
#   ~/.local/bin/gaia-ide                         the whole IDE (static, scripts inside)
#   ~/.local/bin/gaia-ide-window                  its window (only with --window)
#   ~/.local/share/applications/gaia-ide.desktop  its entry in the app launcher
#   ~/.local/share/icons/…/gaia-ide.svg           its icon
#
# Nothing is installed system-wide and nothing needs root. The binary that
# was there before is kept beside the new one as gaia-ide.previous.
#
#   crates/gaia-ide/scripts/install.sh [--target <rust target>] [--window <file>]
#
# Default target: this machine's architecture, linked against musl, so the
# file runs on any Linux of that architecture with nothing else installed.
#
# The window is drawn by petalTongue (`petaltongue ide`), which is built in
# its own repository: `cargo build --release --bin petaltongue` there, then
# hand the built file to --window. With gaia-ide-window beside gaia-ide the
# launcher opens the window; without it, the page in the browser.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target="$(uname -m)-unknown-linux-musl"
window=""
while [ $# -gt 0 ]; do
  case "$1" in
    --target) target="${2:?--target needs a rust target}"; shift 2 ;;
    --window) window="${2:?--window needs the built petaltongue file}"; shift 2 ;;
    *) echo "not understood: $1" >&2; exit 2 ;;
  esac
done
if [ -n "$window" ]; then
  [ -f "$window" ] || { echo "--window: no such file: $window" >&2; exit 2; }
  # Asked with no display in reach, so this can only ever print its help.
  env -i timeout 10 "$window" ide --help >/dev/null 2>&1 \
    || { echo "--window: $window does not know \`ide\`; build petalTongue from a commit that has it" >&2; exit 2; }
fi

vendor="${GAIA_IDE_VENDOR:-${XDG_DATA_HOME:-$HOME/.local/share}/gaia-ide/vendor}"
if [ ! -f "$vendor/monaco/vs/loader.js" ]; then
  echo "The editor scripts are not on this device yet; fetching them (once)."
  "$here/scripts/fetch-vendor.sh" "$vendor"
fi

echo "building gaia-ide for $target with the editor scripts inside"
( cd "$here" && GAIA_IDE_VENDOR="$vendor" cargo build --release --target "$target" -p gaia-ide --features embed-vendor )
built="$(cd "$here" && cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/$target/release/gaia-ide"

bin="$HOME/.local/bin"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$bin" "$data/applications" "$data/icons/hicolor/scalable/apps"

[ -f "$bin/gaia-ide" ] && cp -p "$bin/gaia-ide" "$bin/gaia-ide.previous"
# Put in place by rename, so a copy that is running keeps its own file.
install -m 755 "$built" "$bin/gaia-ide.new"
mv "$bin/gaia-ide.new" "$bin/gaia-ide"

if [ -n "$window" ]; then
  [ -f "$bin/gaia-ide-window" ] && cp -p "$bin/gaia-ide-window" "$bin/gaia-ide-window.previous"
  install -m 755 "$window" "$bin/gaia-ide-window.new"
  mv "$bin/gaia-ide-window.new" "$bin/gaia-ide-window"
fi

install -m 644 "$here/packaging/gaia-ide.svg" "$data/icons/hicolor/scalable/apps/gaia-ide.svg"
sed "s|^Exec=\\(.*\\)gaia-ide$|Exec=\\1$bin/gaia-ide|" "$here/packaging/gaia-ide.desktop" > "$data/applications/gaia-ide.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" 2>/dev/null || true

echo
echo "installed: $bin/gaia-ide ($(du -h "$bin/gaia-ide" | cut -f1), $(file -b "$bin/gaia-ide" | cut -d, -f1-2))"
if [ -f "$bin/gaia-ide-window" ]; then
  echo "window:    $bin/gaia-ide-window ($(du -h "$bin/gaia-ide-window" | cut -f1)); the launcher opens it"
else
  echo "window:    not installed (see --window); the launcher opens the page in the browser"
fi
echo "launcher:  $data/applications/gaia-ide.desktop"
echo "A copy that is already running keeps running the old file until it is restarted."
