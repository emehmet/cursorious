#!/bin/bash
# Builds Cursorious.app at the given path and signs it with the hardened
# runtime, as notarization requires, so that what is installed for testing is
# what is released.
#
#   scripts/bundle.sh PATH/Cursorious.app SIGNING_IDENTITY [timestamp]
#
# An empty identity gives an ad-hoc signature. "timestamp" asks Apple for a
# secure timestamp, which notarization needs and which takes a moment online.
set -euo pipefail
cd "$(dirname "$0")/.."

APP="$1"
case "$APP" in *.app) ;; *) echo "The path must end in .app: $APP"; exit 1 ;; esac
SIGN="${2:-}"
STAMP=--timestamp=none
[ "${3:-}" = timestamp ] && STAMP=--timestamp

ID=io.github.emehmet.cursorious
VERSION=$(awk -F'"' '/^version/ {print $2; exit}' Cargo.toml)
TARGET="${CARGO_TARGET_DIR:-target}"

cargo build --release --locked
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$TARGET/release/cursorious" "$APP/Contents/MacOS/"
cp LICENSE "$APP/Contents/Resources/"
# The user gives this folder to Chrome, see "Connect Chrome…" in the menu.
cp -R extension "$APP/Contents/Resources/"
rm -rf "$APP/Contents/Resources/extension/test"
find "$APP/Contents/Resources/extension" -name .DS_Store -delete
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
codesign --force --options runtime "$STAMP" --sign "${SIGN:--}" --identifier "$ID" "$APP"
codesign --verify --strict "$APP"
