#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Bring the editor (Monaco) and terminal (xterm.js) scripts onto this device,
# once, so the IDE never loads anything from the internet while it runs.
#
# Versions are pinned. npm checks each package against the checksum the
# registry publishes for that version before unpacking it.
#
#   crates/gaia-ide/scripts/fetch-vendor.sh [destination]
#
# Destination: $1, else $GAIA_IDE_VENDOR, else ~/.local/share/gaia-ide/vendor
set -euo pipefail

MONACO=0.52.2
XTERM=5.5.0
XTERM_FIT=0.10.0

DEST="${1:-${GAIA_IDE_VENDOR:-${XDG_DATA_HOME:-$HOME/.local/share}/gaia-ide/vendor}}"

command -v npm >/dev/null || { echo "npm is needed to fetch the packages" >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"

echo "fetching monaco-editor@$MONACO, @xterm/xterm@$XTERM, @xterm/addon-fit@$XTERM_FIT"
npm pack --silent "monaco-editor@$MONACO" "@xterm/xterm@$XTERM" "@xterm/addon-fit@$XTERM_FIT" >/dev/null

unpack() { mkdir -p "$2" && tar -xzf "$1" -C "$2" --strip-components=1; }
unpack "monaco-editor-$MONACO.tgz" monaco
unpack "xterm-xterm-$XTERM.tgz" xterm
unpack "xterm-addon-fit-$XTERM_FIT.tgz" fit

for need in monaco/min/vs/loader.js monaco/min/vs/editor/editor.main.js \
            xterm/lib/xterm.js xterm/css/xterm.css fit/lib/addon-fit.js; do
  [ -s "$need" ] || { echo "package layout changed: $need is missing" >&2; exit 1; }
done

# Build the new tree beside the old one, then swap, so a failed run never
# leaves a half-written vendor directory.
mkdir -p "$(dirname "$DEST")"
new="$DEST.new.$$"
rm -rf "$new"
mkdir -p "$new/monaco" "$new/xterm"
cp -r monaco/min/vs "$new/monaco/vs"
cp monaco/LICENSE "$new/monaco/LICENSE"
cp xterm/lib/xterm.js xterm/css/xterm.css "$new/xterm/"
cp fit/lib/addon-fit.js "$new/xterm/"
cp xterm/LICENSE "$new/xterm/LICENSE"
cat > "$new/VERSIONS" <<EOF
monaco-editor $MONACO (MIT)
@xterm/xterm $XTERM (MIT)
@xterm/addon-fit $XTERM_FIT (MIT)
fetched $(date -u +%Y-%m-%dT%H:%M:%SZ) from the npm registry
EOF

old="$DEST.old.$$"
[ -e "$DEST" ] && mv "$DEST" "$old"
mv "$new" "$DEST"
rm -rf "$old"

echo "vendored into $DEST ($(du -sh "$DEST" | cut -f1))"
cat "$DEST/VERSIONS"
