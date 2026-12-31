#!/usr/bin/env bash
# Build the JNI harness .so for Linux CI (Phase 5).
# Usage: ./build.sh <output_dir>
set -euo pipefail

OUT_DIR="${1:-target/debug}"
mkdir -p "$OUT_DIR"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# The harness calls no libc functions, so build it freestanding:
# -nostdlib -fno-stack-protector keeps host runtime symbols
# (__stack_chk_fail, __cxa_finalize, _ITM_*, __gmon_start__) out of the
# .so, which the custom NDK loader cannot resolve.
cc -std=c99 -shared -fPIC -O2 -Wall -Wextra -Werror \
    -nostdlib -fno-stack-protector \
    -I"$SCRIPT_DIR" \
    -o "$OUT_DIR/libjni_harness.so" \
    "$SCRIPT_DIR/jni_harness.c"

echo "Built $OUT_DIR/libjni_harness.so"
