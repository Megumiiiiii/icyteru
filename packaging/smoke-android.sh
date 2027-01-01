#!/usr/bin/env bash
# Starts the APK on an emulator: it must stay alive, and Kotlin must reach Rust.
set -euo pipefail
apk=$1
app=dev.megumii.icyteru.nativeapp
adb install -r "$apk"
adb logcat -c
adb shell pm grant "$app" android.permission.POST_NOTIFICATIONS || true
adb shell am start -W -n "$app/.IcyteruNativeActivity"
sleep 25
adb exec-out screencap -p > smoke.png || true
alive=$(adb shell pidof "$app" || true)
adb shell input keyevent KEYCODE_HOME
sleep 4
adb logcat -d > smoke.log
grep -E 'IcyteruNative|AndroidRuntime|UnsatisfiedLink|No implementation' smoke.log | tail -60 || true
[ -n "$alive" ] || { echo "::error::The app is not running."; exit 1; }
if grep -qE 'BRIDGE BROKEN|PANIC:|FATAL EXCEPTION' smoke.log; then echo "::error::See the log above."; exit 1; fi
grep -q 'foreground: true' smoke.log
grep -q 'foreground: false' smoke.log
echo "The app runs and Kotlin reaches Rust."
