#!/bin/bash
# Builds the release of Cursorious: signed with a Developer ID, notarized by
# Apple and stapled, so that it opens without a warning on any Mac. Leaves
# dist/Cursorious-VERSION.zip and its SHA-256 checksum.
#
#   scripts/release.sh
#
# Needs a "Developer ID Application" certificate in the keychain and notary
# credentials stored once under a profile name, "cursorious" unless
# CURSORIOUS_NOTARY_PROFILE says otherwise:
#
#   xcrun notarytool store-credentials cursorious
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(awk -F'"' '/^version/ {print $2; exit}' Cargo.toml)
PROFILE="${CURSORIOUS_NOTARY_PROFILE:-cursorious}"
SIGN=$(security find-identity -v -p codesigning | awk '/Developer ID Application/ {print $2; exit}')
if [ -z "$SIGN" ]; then
    echo "A Developer ID Application certificate is needed in the keychain."
    exit 1
fi
if ! xcrun notarytool history --keychain-profile "$PROFILE" >/dev/null 2>&1; then
    echo "No notary credentials under \"$PROFILE\". Store them once with:"
    echo "  xcrun notarytool store-credentials $PROFILE"
    exit 1
fi

rm -rf dist
mkdir dist
APP=dist/Cursorious.app
scripts/bundle.sh "$APP" "$SIGN" timestamp

# Apple notarizes a zip, but the ticket is stapled to the app itself.
ditto -c -k --keepParent "$APP" dist/notarize.zip
xcrun notarytool submit dist/notarize.zip --keychain-profile "$PROFILE" --wait
rm dist/notarize.zip
xcrun stapler staple "$APP"
xcrun stapler validate "$APP"
spctl --assess --type execute --verbose "$APP"

ZIP="dist/Cursorious-$VERSION.zip"
ditto -c -k --keepParent "$APP" "$ZIP"
(cd dist && shasum -a 256 "$(basename "$ZIP")" > "$(basename "$ZIP").sha256")
echo "Ready: $ZIP"
cat "$ZIP.sha256"
