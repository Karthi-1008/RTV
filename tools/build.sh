#!/usr/bin/env bash
# One command: Rust core -> APK. Pass TARGETS to override the ABI list.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SDK="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/AppData/Local/Android/Sdk}}"
NDK="${ANDROID_NDK_VERSION:-26.1.10909125}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$SDK/ndk/$NDK}"
export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
export JAVA_HOME="${JAVA_HOME:-/c/Program Files/Microsoft/jdk-17.0.20.101-hotspot}"

TARGETS="${TARGETS:-armeabi-v7a arm64-v8a x86_64}"

case "$TARGETS" in
  *arm64-v8a*) : ;;
esac

ndk_targets=()
for abi in $TARGETS; do
  case "$abi" in
    armeabi-v7a) ndk_targets+=(-t armv7-linux-androideabi) ;;
    arm64-v8a)   ndk_targets+=(-t aarch64-linux-android) ;;
    x86_64)      ndk_targets+=(-t x86_64-linux-android) ;;
    *) echo "unknown ABI: $abi" >&2; exit 2 ;;
  esac
done

echo "== Rust core =="
cd "$ROOT"
cargo ndk --platform 29 "${ndk_targets[@]}" -o android/app/src/main/jniLibs build --release

echo "== APK =="
cd "$ROOT/android"
./gradlew --quiet assembleRelease

APK="$ROOT/android/app/build/outputs/apk/release/app-release.apk"
ls -lh "$APK"
