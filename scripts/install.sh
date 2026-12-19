#!/bin/bash
# Builds Cursorious.app, signs it and installs it in /Applications.
#
# macOS ties the Accessibility permission to the signature. With a signing
# certificate the permission survives rebuilds. Without one this falls back to
# an ad-hoc signature and you have to allow the app again after every build.
#
#   scripts/install.sh
#   CURSORIOUS_SIGN_ID="Developer ID Application: ..." scripts/install.sh
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(awk -F'"' '/^version/ {print $2; exit}' Cargo.toml)
DEST=/Applications/Cursorious.app
SIGN="${CURSORIOUS_SIGN_ID:-$(security find-identity -v -p codesigning | awk '/Developer ID Application|Apple Development/ {print $2; exit}')}"

STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/Cursorious.app"
scripts/bundle.sh "$APP" "$SIGN"

pkill -f "$DEST/Contents/MacOS/cursorious$" && sleep 1 || true
rm -rf "$DEST"
ditto "$APP" "$DEST"
# macOS may need a moment to notice the replaced application.
open -g "$DEST" 2>/dev/null || { sleep 2; open -g "$DEST"; }
echo "Installed Cursorious $VERSION. Add it to Claude Code with:"
echo "  claude mcp add --scope user cursorious -- $DEST/Contents/MacOS/cursorious --mcp"
