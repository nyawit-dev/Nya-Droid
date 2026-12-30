#!/usr/bin/env bash
# Package NyawitDroid macOS .dmg with Hardened Runtime + allow-jit entitlements (Fase 7).
set -euo pipefail

VERSION="${1:-0.1.0}"
OUT_DIR="target/dist"
APP="$OUT_DIR/NyawitDroid.app"
DMG="$OUT_DIR/NyawitDroid-${VERSION}-arm64.dmg"

cargo build --release -p nyctl
rm -rf "$APP" "$DMG"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/nyctl "$APP/Contents/MacOS/nyctl"

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>NyawitDroid</string>
  <key>CFBundleExecutable</key><string>nyctl</string>
  <key>CFBundleIdentifier</key><string>org.nyawitdroid.runtime</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
</dict></plist>
EOF

if [ -n "${APPLE_SIGN_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp \
    --entitlements packaging/macos/entitlements.plist \
    --sign "$APPLE_SIGN_IDENTITY" "$APP"
fi

hdiutil create -volname "NyawitDroid" -srcfolder "$APP" -ov -format UDZO "$DMG"
echo "Packaged $DMG"
