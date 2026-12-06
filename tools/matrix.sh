#!/usr/bin/env bash
# Runs every file in the TV's MediaTest folder through Vaultline and records
# what the decoder actually did. Each launch gets a unique token that the app
# echoes in its log line, so a slow write or a stale intent can never attribute
# one file's result to another.
set -uo pipefail

SERIAL="${ANDROID_SERIAL:-192.168.0.9:5555}"
DIR="${MATRIX_DIR:-/storage/emulated/0/Android/data/dev.vaultline.tv/files/MediaTest}"
OUT="${MATRIX_OUT:-recon/matrix.txt}"
PKG=dev.vaultline.tv

: > "$OUT"
adb -s "$SERIAL" shell "ls $DIR" </dev/null | tr -d '\r' | sort > /tmp/matrix_files.txt

index=0
run_one() {
    local file="$1" wait="$2" pattern="$3"
    index=$((index + 1))
    local token="t$index"
    adb -s "$SERIAL" shell am force-stop "$PKG" </dev/null >/dev/null 2>&1
    sleep 1
    adb -s "$SERIAL" logcat -c </dev/null
    adb -s "$SERIAL" shell "am start -n $PKG/.MainActivity --es token $token --es play '$DIR/$file'" </dev/null >/dev/null 2>&1
    sleep "$wait"
    local line
    line=$(adb -s "$SERIAL" logcat -d -s Vaultline:* </dev/null \
        | grep -E "$pattern" | grep -F "token=$token " | tail -1 | sed 's/.*Vaultline: //')
    printf '%s :: %s\n' "$file" "${line:-NO_SIGNAL}" >> "$OUT"
    adb -s "$SERIAL" shell am force-stop "$PKG" </dev/null >/dev/null 2>&1
}

while IFS= read -r file; do
    case "$file" in
        *.mp4|*.mkv|*.webm|*.ts|*.avi) run_one "$file" 7 "play ready|play error" ;;
        *.jpg|*.jpeg|*.png|*.gif|*.webp|*.bmp|*.tif|*.tiff|*.ico|*.tga|*.ppm|*.heic|*.avif)
            run_one "$file" 6 "image .*decoded=|image failed" ;;
    esac
done < /tmp/matrix_files.txt

echo "MATRIX_DONE" >> "$OUT"
