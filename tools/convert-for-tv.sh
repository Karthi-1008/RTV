#!/usr/bin/env bash
# Convert a file this TV cannot decode into one it plays.
#
# The TCL C06 (MT5867) hardware decoder is H.264 8-bit 4:2:0 only. It cannot
# decode High 10 (10-bit), High 4:2:2 (the "High 122" error), High 4:4:4, 4K,
# or DTS/TrueHD audio, and WMV/ASF/RealMedia containers are unreadable. No
# in-app setting changes that, so the file is re-encoded on a machine that can
# decode it (PC, Mac, laptop, Raspberry Pi 4+, a phone running Termux).
#
# Output: H.264 High 8-bit 4:2:0, at most 1920x1080, original frame rate kept
# (50/60 fps stays 50/60 fps), AAC stereo, MP4 with the index up front.
#
#   tools/convert-for-tv.sh movie.mkv              -> movie.tv.mp4
#   tools/convert-for-tv.sh movie.mkv out.mp4      -> out.mp4
#   tools/convert-for-tv.sh /path/to/folder        -> every video in it, next to the originals
#
# Options (environment variables):
#   CRF=20        quality, lower = bigger/better (18-23 is sensible)
#   PRESET=medium x264 speed: ultrafast..veryslow (use "fast" for long files)
#   MAXRATE=30M   peak bitrate cap; the TV was measured up to 40 Mbps
#   HW=1          use a hardware encoder if found (h264_nvenc/qsv/videotoolbox/vaapi);
#                 much faster, slightly larger files
set -euo pipefail

if [ $# -lt 1 ]; then
  sed -n '2,24p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
fi
for tool in ffmpeg ffprobe; do
  command -v "$tool" >/dev/null 2>&1 || { echo "$tool is required (any recent build with libx264)" >&2; exit 2; }
done

CRF="${CRF:-20}"
PRESET="${PRESET:-medium}"
MAXRATE="${MAXRATE:-30M}"
HW="${HW:-0}"

pick_encoder() {
  if [ "$HW" = "1" ]; then
    local enc
    for enc in h264_nvenc h264_qsv h264_videotoolbox h264_vaapi; do
      if ffmpeg -hide_banner -encoders 2>/dev/null | grep -q " $enc "; then echo "$enc"; return; fi
    done
    echo "no hardware H.264 encoder found, using libx264" >&2
  fi
  echo libx264
}

convert_one() {
  local input="$1" output="$2"

  if [ -e "$output" ]; then
    echo "skip (exists): $output"
    return 0
  fi

  local codec profile pix height
  codec=$(ffprobe -v error -select_streams v:0 -show_entries stream=codec_name -of csv=p=0 "$input" | head -n1)
  profile=$(ffprobe -v error -select_streams v:0 -show_entries stream=profile -of csv=p=0 "$input" | head -n1)
  pix=$(ffprobe -v error -select_streams v:0 -show_entries stream=pix_fmt -of csv=p=0 "$input" | head -n1)
  height=$(ffprobe -v error -select_streams v:0 -show_entries stream=height -of csv=p=0 "$input" | head -n1)
  echo "input : $input  [$codec / $profile / $pix / ${height}p]"

  local audio=()
  if ffprobe -v error -select_streams a:0 -show_entries stream=index -of csv=p=0 "$input" | grep -q .; then
    # AAC for everything: DTS/TrueHD/FLAC/PCM are re-encoded, and this also
    # downmixes to stereo, which the TV always outputs correctly.
    audio=(-c:a aac -b:a 192k -ac 2)
  fi

  local enc
  enc=$(pick_encoder)
  local venc=()
  case "$enc" in
    libx264)
      # x264 writes primaries/transfer only when told explicitly: ffmpeg's
      # -color_primaries/-color_trc reach the container but not the bitstream on
      # current builds, so the tags are also passed as encoder params.
      venc=(-c:v libx264 -profile:v high -preset "$PRESET" -crf "$CRF" -maxrate "$MAXRATE" -bufsize "$(( ${MAXRATE%M} * 2 ))M" \
        -x264-params colorprim=bt709:transfer=bt709:colormatrix=bt709) ;;
    h264_nvenc)
      venc=(-c:v h264_nvenc -profile:v high -preset p5 -rc vbr -cq 23 -b:v 0 -maxrate "$MAXRATE") ;;
    h264_qsv)
      venc=(-c:v h264_qsv -profile:v high -global_quality 23 -maxrate "$MAXRATE") ;;
    h264_videotoolbox)
      venc=(-c:v h264_videotoolbox -profile:v high -b:v 12M -maxrate "$MAXRATE") ;;
    h264_vaapi)
      venc=(-c:v h264_vaapi -profile:v high -qp 22) ;;
  esac

  # Scale only down (never up). format=yuv420p is what drops 10-bit / 4:2:2 to
  # the 8-bit 4:2:0 the TV decodes. The BT.709 tags are written explicitly so
  # the colours are the same as the source after the pixel-format change.
  local vf="scale='min(1920,iw)':-2:flags=lanczos,format=yuv420p"
  [ "$enc" = "h264_vaapi" ] && vf="scale='min(1920,iw)':-2,format=nv12,hwupload"
  local vaapi=()
  [ "$enc" = "h264_vaapi" ] && vaapi=(-vaapi_device /dev/dri/renderD128)

  ffmpeg -y -hide_banner -loglevel warning -stats "${vaapi[@]}" -i "$input" \
    -map 0:v:0 -map 0:a:0? -sn -dn \
    -vf "$vf" \
    "${venc[@]}" \
    -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv \
    "${audio[@]}" \
    -movflags +faststart \
    "$output.part.mp4"
  mv "$output.part.mp4" "$output"

  echo "output: $output  [$(ffprobe -v error -select_streams v:0 -show_entries stream=profile,pix_fmt,width,height,r_frame_rate -of csv=p=0 "$output")]"
}

target="$1"
if [ -d "$target" ]; then
  found=0
  while IFS= read -r -d '' f; do
    case "$f" in *.tv.mp4) continue ;; esac
    found=1
    convert_one "$f" "${f%.*}.tv.mp4"
  done < <(find "$target" -maxdepth 1 -type f \( -iname '*.mkv' -o -iname '*.mp4' -o -iname '*.mov' -o -iname '*.mxf' -o -iname '*.avi' -o -iname '*.ts' -o -iname '*.m2ts' -o -iname '*.wmv' -o -iname '*.webm' \) -print0 | sort -z)
  [ "$found" = 1 ] || echo "no video files in $target"
else
  convert_one "$target" "${2:-${target%.*}.tv.mp4}"
fi
echo "done. Copy the .tv.mp4 files to the TV or USB stick."
