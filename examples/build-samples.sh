#!/usr/bin/env bash
# Rebuild examples/hello/hello.dex and examples/calc/calc.dex from the
# committed Java sources using javac + d8 (Fase 0). Linux/macOS.
# Requires: a JDK (JAVA_HOME or javac on PATH) and an Android SDK with
# build-tools (ANDROID_HOME, default: ~/Android/Sdk or ~/Library/Android/sdk).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
[ -d "$SDK" ] || SDK="$HOME/Library/Android/sdk"
BUILD_TOOLS="$(ls -d "$SDK"/build-tools/*/ | sort -V | tail -n1)"
[ -n "$BUILD_TOOLS" ] || { echo "no build-tools under $SDK/build-tools" >&2; exit 1; }
D8="$BUILD_TOOLS/d8"
[ -x "$D8" ] || D8="$BUILD_TOOLS/d8.bat"

WORK="$SCRIPT_DIR/.build-tmp"
mkdir -p "$WORK/classes"

"${JAVA_HOME:+$JAVA_HOME/bin/}javac" --release 8 -d "$WORK/classes" \
    "$SCRIPT_DIR/hello/Hello.java" "$SCRIPT_DIR/calc/Calc.java"

for pair in "Hello:hello" "Calc:calc"; do
    name="${pair%%:*}"; dir="${pair##*:}"
    "$D8" --release --output "$SCRIPT_DIR/$dir" "$WORK/classes/$name.class"
    mv -f "$SCRIPT_DIR/$dir/classes.dex" "$SCRIPT_DIR/$dir/$dir.dex"
    echo "built $SCRIPT_DIR/$dir/$dir.dex"
done
