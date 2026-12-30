#!/usr/bin/env bash
# Build examples/fase3/app3.dex (TestApp3) against the framework. Fase 3.
set -euo pipefail

BASE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$BASE/../.." && pwd)"

"$ROOT/framework/build.sh"

SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
[ -d "$SDK" ] || SDK="$HOME/Library/Android/sdk"
BUILD_TOOLS="$(ls -d "$SDK"/build-tools/*/ | sort -V | tail -n1)"
FRAMEWORK_JAR="$ROOT/framework/.build-tmp/framework.jar"
[ -f "$FRAMEWORK_JAR" ] || { echo "framework jar not found: $FRAMEWORK_JAR" >&2; exit 1; }

JAVAC="${JAVA_HOME:+$JAVA_HOME/bin/}javac"
WORK="$BASE/.build-tmp"
mkdir -p "$WORK/classes"

"$JAVAC" -source 8 -target 8 -cp "$FRAMEWORK_JAR" -d "$WORK/classes" \
    "$BASE/TestApp3.java"

"$BUILD_TOOLS/d8" --release --lib "$FRAMEWORK_JAR" --output "$BASE" \
    "$WORK/classes/TestApp3.class" "$WORK/classes/"'TestApp3$1.class'
mv -f "$BASE/classes.dex" "$BASE/app3.dex"
echo "built $BASE/app3.dex"
