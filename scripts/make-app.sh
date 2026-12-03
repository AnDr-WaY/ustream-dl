#!/bin/sh
# Bundle a release binary into UstreamDL.app, sign it and zip it.
# Usage: scripts/make-app.sh [release-binary] [output-dir]
set -eu
BIN="${1:-target/release/ustream-dl}"
OUT="${2:-dist}"
APP="UstreamDL.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$OUT"
cp assets/icon.icns "$APP/Contents/Resources/icon.icns"
VERSION=$(sed -n "s/^version = \"\(.*\)\"$/\1/p" Cargo.toml | head -1)
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.andrway.ustreamdl</string>
  <key>CFBundleName</key><string>UstreamDL</string>
  <key>CFBundleDisplayName</key><string>U:Stream Downloader</string>
  <key>CFBundleExecutable</key><string>ustream-dl</string>
  <key>CFBundleIconFile</key><string>icon.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
cp "$BIN" "$APP/Contents/MacOS/ustream-dl"
IDENT=$(security find-identity -v -p codesigning | grep "ZAI Usage Dev" | head -1 | awk "{print \$2}")
if [ -n "$IDENT" ]; then
  echo "signing with $IDENT"
  codesign --force --deep --options runtime --sign "$IDENT" "$APP"
else
  echo "no codesign identity, ad-hoc signing"
  codesign --force --options runtime --sign - "$APP"
fi
zip -qr "$OUT/UstreamDL-macos.zip" "$APP"
echo "bundled: $OUT/UstreamDL-macos.zip"
