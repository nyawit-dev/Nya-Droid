#!/usr/bin/env bash
# Rebuild sample.apk from the committed sources in this directory
# (javac + d8 + aapt2 link + aapt add + zipalign). Fase 1 fixture.
# Requires: JDK and Android SDK (ANDROID_HOME; default ~/Android/Sdk
# or ~/Library/Android/sdk) with build-tools and platforms/android-33*.
#
# Note: the .so files added are text stubs whose only purpose is to
# exercise ABI listing in `nyctl inspect`; Fase 5 replaces them.
set -euo pipefail

BASE="$(cd "$(dirname "$0")" && pwd)"
SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
[ -d "$SDK" ] || SDK="$HOME/Library/Android/sdk"

BUILD_TOOLS="$(ls -d "$SDK"/build-tools/*/ | sort -V | tail -n1)"
[ -n "$BUILD_TOOLS" ] || { echo "no build-tools under $SDK/build-tools" >&2; exit 1; }

JAR=""
for p in android-33 android-33-ext4; do
    [ -s "$SDK/platforms/$p/android.jar" ] && JAR="$SDK/platforms/$p/android.jar" && break
done
[ -n "$JAR" ] || JAR="$(ls -d "$SDK"/platforms/*/android.jar | sort -V | tail -n1)"
[ -n "$JAR" ] || { echo "no android.jar under $SDK/platforms" >&2; exit 1; }

JAVAC="${JAVA_HOME:+$JAVA_HOME/bin/}javac"
WORK="$BASE/.build-tmp"
mkdir -p "$WORK/classes" "$WORK/stage/lib/arm64-v8a" "$WORK/stage/lib/x86_64"

"$JAVAC" -source 8 -target 8 -cp "$JAR" -d "$WORK/classes" \
    "$BASE/src/com/example/nyawithello/MainActivity.java" \
    "$BASE/src/com/example/nyawithello/SettingsActivity.java"

"$BUILD_TOOLS/d8" --release --lib "$JAR" --output "$WORK/stage" \
    "$WORK/classes/com/example/nyawithello/MainActivity.class" \
    "$WORK/classes/com/example/nyawithello/SettingsActivity.class"

"$BUILD_TOOLS/aapt2" compile --dir "$BASE/res" -o "$WORK/compiled.zip"
"$BUILD_TOOLS/aapt2" link -o "$WORK/sample-unsigned.apk" -I "$JAR" \
    --manifest "$BASE/AndroidManifest.xml" "$WORK/compiled.zip"

printf 'stub libhello.so for Fase1 ABI listing only\n' > "$WORK/stage/lib/arm64-v8a/libhello.so"
printf 'stub libhello.so for Fase1 ABI listing only\n' > "$WORK/stage/lib/x86_64/libhello.so"

(cd "$WORK/stage" && "$BUILD_TOOLS/aapt" add "$WORK/sample-unsigned.apk" \
    classes.dex lib/arm64-v8a/libhello.so lib/x86_64/libhello.so)

"$BUILD_TOOLS/zipalign" -f 4 "$WORK/sample-unsigned.apk" "$BASE/sample.apk"
echo "built $BASE/sample.apk"
