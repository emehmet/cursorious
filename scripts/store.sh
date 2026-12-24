#!/bin/bash
# Makes the zip for the Chrome Web Store from extension/ and checks it. Leaves
# dist/cursorious-chrome-VERSION.zip. scripts/release.sh empties dist/, so run
# this after it.
#
#   scripts/store.sh
#   scripts/store.sh --check FILE.zip     only checks that one
#
# The store gives the extension a key of its own and refuses one in the manifest.
# The folder in Cursorious.app keeps it, as its ID follows from it.
set -euo pipefail
START="$PWD"
cd "$(dirname "$0")/.."

VERSION=$(awk -F'"' '/^version/ {print $2; exit}' Cargo.toml)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

fail() { echo "Not for the store: $1"; exit 1; }

check() {
    local files manifest="$WORK/manifest.json" text size icon
    files=$(unzip -Z1 "$1")
    ! grep -qE '(^|/)test(/|$)' <<<"$files" || fail "test/ is in it."
    ! grep -q '\.DS_Store' <<<"$files" || fail ".DS_Store is in it."
    unzip -p "$1" manifest.json > "$manifest" || fail "manifest.json is not at its root."
    value() { plutil -extract "$1" raw -o - "$manifest" 2>/dev/null; }
    ! value key >/dev/null || fail "the manifest has a \"key\"."
    text=$(value description) || fail "the manifest has no description."
    [ "${#text}" -gt 0 ] && [ "${#text}" -le 132 ] || fail "the description has ${#text} characters, 132 are allowed."
    [ "$(value version)" = "$VERSION" ] || fail "the version of the manifest is not $VERSION."
    for size in 16 32 48 128; do
        icon=$(value "icons.$size") || fail "the manifest has no icon with $size pixels."
        unzip -p "$1" "$icon" > "$WORK/icon.png" 2>/dev/null || fail "the icon $icon is missing."
        file "$WORK/icon.png" | grep -q "PNG image data, $size x $size," || fail "the icon $icon is no PNG with $size pixels."
    done
}

if [ "${1:-}" = --check ]; then
    cd "$START"
    check "$2"
    exit
fi

mkdir "$WORK/extension"
cp -R extension/ "$WORK/extension/"
rm -rf "$WORK/extension/test"
find "$WORK/extension" -name .DS_Store -delete
# Only this line, so that the rest stays as it is written.
sed -i '' '/^  "key": /d' "$WORK/extension/manifest.json"
mkdir -p dist
ZIP="$PWD/dist/cursorious-chrome-$VERSION.zip"
rm -f "$ZIP"
(cd "$WORK/extension" && zip -qrX "$WORK/store.zip" .)
check "$WORK/store.zip"
mv "$WORK/store.zip" "$ZIP"
echo "Ready: $ZIP"
