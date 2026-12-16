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

ID=io.github.emehmet.cursorious
VERSION=$(awk -F'"' '/^version/ {print $2; exit}' Cargo.toml)
TARGET="${CARGO_TARGET_DIR:-target}"
DEST=/Applications/Cursorious.app
SIGN="${CURSORIOUS_SIGN_ID:-$(security find-identity -v -p codesigning | awk '/Developer ID Application|Apple Development/ {print $2; exit}')}"

cargo build --release --locked
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/Cursorious.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$TARGET/release/cursorious" "$APP/Contents/MacOS/"
cp LICENSE "$APP/Contents/Resources/"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>$ID</string>
  <key>CFBundleName</key><string>Cursorious</string>
  <key>CFBundleExecutable</key><string>cursorious</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSUIElement</key><true/>
</dict></plist>
PLIST
[ -n "$SIGN" ] || echo "No signing certificate found, using an ad-hoc signature."
codesign --force --timestamp=none --sign "${SIGN:--}" --identifier "$ID" "$APP"
codesign --verify --strict "$APP"

pkill -f "$DEST/Contents/MacOS/cursorious$" && sleep 1 || true
rm -rf "$DEST"
ditto "$APP" "$DEST"
# macOS may need a moment to notice the replaced application.
open -g "$DEST" 2>/dev/null || { sleep 2; open -g "$DEST"; }
echo "Installed Cursorious $VERSION. Add it to Claude Code with:"
echo "  claude mcp add --scope user cursorious -- $DEST/Contents/MacOS/cursorious --mcp"
