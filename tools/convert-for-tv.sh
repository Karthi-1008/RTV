#!/usr/bin/env bash
# Convert a file this TV cannot decode into one it plays.
#
# The TCL C06 has no decoder for 10-bit/4:2:2 H.264, nothing above 1080p, and no
# DTS/TrueHD audio. Those are hardware gaps: the TV cannot decode the stream at
# all, so no in-app setting can fix them. This script re-encodes on a machine that
# can, down to exactly what the panel handles (verified in docs/MEDIA_MATRIX.md):
# H.264 High 8-bit 4:2:0, max 1920x1080, AAC stereo.
#
#   tools/convert-for-tv.sh movie.mkv            -> movie.tv.mp4
#   tools/convert-for-tv.sh movie.mkv out.mp4    -> out.mp4
set -euo pipefail

if [ $# -lt 1 ]; then
  echo "usage: $0 <input> [output.mp4]" >&2
  exit 2
fi
if ! command -v ffmpeg >/dev/null 2>&1; then
  echo "ffmpeg is required (any recent build with libx264)" >&2
  exit 2
fi

input="$1"
output="${2:-${input%.*}.tv.mp4}"

# DTS/TrueHD are re-encoded to AAC because this TV has no decoder for them.
audio=()
if ffprobe -v error -select_streams a:0 -show_entries stream=index -of csv=p=0 "$input" | grep -q .; then
  audio=(-c:a aac -b:a 192k -ac 2)
fi

ffmpeg -y -hide_banner -loglevel warning -stats -i "$input" \
  -map 0:v:0 -map 0:a:0? \
  -vf "scale='min(1920,iw)':-2:flags=lanczos,format=yuv420p" \
  -c:v libx264 -profile:v high -level 4.1 -preset medium -crf 20 \
  "${audio[@]}" \
  -movflags +faststart \
  "$output"

echo "wrote $output"
