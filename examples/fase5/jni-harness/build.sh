#!/usr/bin/env bash
# Build the JNI harness .so for Linux CI (Fase 5).
# Usage: ./build.sh <output_dir>
set -euo pipefail

OUT_DIR="${1:-target/debug}"
mkdir -p "$OUT_DIR"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

cc -std=c99 -shared -fPIC -O2 -Wall \
    -I"$SCRIPT_DIR" \
    -o "$OUT_DIR/libjni_harness.so" \
    "$SCRIPT_DIR/jni_harness.c"

echo "Built $OUT_DIR/libjni_harness.so"
