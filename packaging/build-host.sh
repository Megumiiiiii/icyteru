#!/usr/bin/env bash
# The small program that runs interactive artifacts on Android (android/host.c).
set -euo pipefail
cd "$(dirname "$0")/.."
out=android/app/src/main/jniLibs/arm64-v8a
mkdir -p "$out"
"$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android26-clang" \
  -O2 -s -fPIE -pie -Wl,-z,max-page-size=16384 android/host.c -ldl -o "$out/libicyteru_host.so"
