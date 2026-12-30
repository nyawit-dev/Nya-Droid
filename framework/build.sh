#!/usr/bin/env bash
# Build framework/framework.dex (+ framework.jar) from src/. Fase 2.
set -euo pipefail

BASE="$(cd "$(dirname "$0")" && pwd)"
SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
[ -d "$SDK" ] || SDK="$HOME/Library/Android/sdk"
BUILD_TOOLS="$(ls -d "$SDK"/build-tools/*/ | sort -V | tail -n1)"
[ -n "$BUILD_TOOLS" ] || { echo "no build-tools under $SDK/build-tools" >&2; exit 1; }

JAVAC="${JAVA_HOME:+$JAVA_HOME/bin/}javac"
JAR="${JAVA_HOME:+$JAVA_HOME/bin/}jar"
WORK="$BASE/.build-tmp"
mkdir -p "$WORK/classes"

# shellcheck disable=SC2046
"$JAVAC" -source 8 -target 8 -d "$WORK/classes" \
    $(find "$BASE/src" -name '*.java')

if command -v "$JAR" >/dev/null 2>&1 || [ -x "$JAR" ]; then
    "$JAR" cf "$WORK/framework.jar" -C "$WORK/classes" .
    DEX_INPUT="$WORK/framework.jar"
else
    DEX_INPUT="$WORK/classes"
fi

"$BUILD_TOOLS/d8" --release --output "$BASE" "$DEX_INPUT"
mv -f "$BASE/classes.dex" "$BASE/framework.dex"
echo "built $BASE/framework.dex"
