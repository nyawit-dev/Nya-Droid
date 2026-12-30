#!/usr/bin/env bash
# Package NyawitDroid Linux AppImage layout (Fase 7).
set -euo pipefail

VERSION="${1:-0.1.0}"
OUT_DIR="target/dist"
APPDIR="$OUT_DIR/NyawitDroid.AppDir"

cargo build --release -p nyctl
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin"
cp target/release/nyctl "$APPDIR/usr/bin/nyctl"

cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/nyctl" "$@"
EOF
chmod +x "$APPDIR/AppRun"

cat > "$APPDIR/nyawitdroid.desktop" <<EOF
[Desktop Entry]
Name=NyawitDroid
Exec=nyctl
Type=Application
Categories=Development;
EOF

if command -v appimagetool >/dev/null 2>&1; then
  appimagetool "$APPDIR" "$OUT_DIR/NyawitDroid-${VERSION}-x86_64.AppImage"
  echo "Packaged $OUT_DIR/NyawitDroid-${VERSION}-x86_64.AppImage"
else
  echo "Staged $APPDIR (install appimagetool to produce final .AppImage)"
fi
