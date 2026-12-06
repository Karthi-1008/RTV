#!/usr/bin/env bash
# Build, install and launch on the connected TV; optionally screenshot.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SERIAL="${ANDROID_SERIAL:-192.168.0.9:5555}"
APK="$ROOT/android/app/build/outputs/apk/release/app-release.apk"
PKG="dev.vaultline.tv"

"$ROOT/tools/build.sh"

echo "== install on $SERIAL =="
adb -s "$SERIAL" install -r -g "$APK"

echo "== launch =="
adb -s "$SERIAL" shell am force-stop "$PKG"
adb -s "$SERIAL" shell am start -n "$PKG/.MainActivity"

if [[ "${SHOT:-1}" == "1" ]]; then
  sleep "${SHOT_DELAY:-4}"
  mkdir -p "$ROOT/recon/shots"
  adb -s "$SERIAL" shell screencap -p /sdcard/vaultline.png
  MSYS2_ARG_CONV_EXCL='*' adb -s "$SERIAL" pull /sdcard/vaultline.png "$ROOT/recon/shots/launch.png" >/dev/null
  adb -s "$SERIAL" shell rm -f /sdcard/vaultline.png
  echo "screenshot: recon/shots/launch.png"
fi
