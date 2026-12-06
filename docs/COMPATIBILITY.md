# Compatibility — what this TV can and cannot decode

Device: TCL C06, MStar MT5867, Android 11, 1280×720, 939 MB RAM, **armeabi-v7a
only**. Every claim below was measured on that unit; the raw run log is
`recon/matrix.txt` and the table is `docs/MEDIA_MATRIX.md`.

## The short version

Some files do not play **because the TV has no decoder for them**. That is a
hardware limit, not a setting and not a missing app feature:

| Stream | Status on this TV | Why |
|---|---|---|
| H.264 8-bit 4:2:0 Baseline/Main/High, 1–40 Mbps, up to 1080p60 | plays | hardware decoder |
| HEVC 8-bit **and Main10** up to 1080p | plays | hardware decoder |
| AV1 up to 720p, VP9 up to 1080p | plays | `c2.android.av1.decoder`, `c2.android.vp9.decoder` |
| MPEG-2 (TS), MPEG-4 ASP (AVI) | plays | AOSP decoders |
| **H.264 High 10 (10-bit)** | **no** | decoder is 8-bit only (`NO_EXCEEDS_CAPABILITIES`) |
| **H.264 High 4:2:2** | **no** | profile outside the decoder |
| **Any 4K / 3840×2160** | **no** | panel and decoder cap at 1920×1088 |
| **DTS, TrueHD, Atmos** | **silent** | no such audio decoder; video still plays |
| WMV/ASF, RealMedia containers | **no** | no extractor in the platform |

The app says which stream is at fault instead of showing a raw Media3 dump, and
a file with several audio tracks plays the first one the TV can decode.

## Why the app cannot simply re-encode them itself

"Drop the quality so it plays" means decode → scale → re-encode. The decode step
is exactly what the TV cannot do for those streams, and the encoder cannot help
with a stream it never receives. On top of that, a software 10-bit H.264 decoder
at 1080p would not run in real time on a 1.2 GHz ARMv7 core with 939 MB of RAM.

So conversion has to happen where a decoder exists. The repository ships the
exact recipe this panel was verified with:

```bash
tools/convert-for-tv.sh movie.mkv          # -> movie.tv.mp4
tools/convert-for-tv.sh movie.mkv out.mp4  # explicit output
```

It produces **H.264 High, 8-bit 4:2:0, at most 1920×1080, AAC stereo**, which is
the intersection of everything this TV plays. Verified on the unit:

| Input | Output | Result on TV |
|---|---|---|
| `h264_high10_10bit.mkv` (High 10, 1080p) | `avc1.640029` 1920×1080 | **plays** (`play ready`) |
| `h264_4k_25mbps.mp4` (3840×2160) | `avc1.640029` 1920×1080 | **plays** (`play ready`) |

A DTS or TrueHD track is re-encoded to AAC in the same pass, so those films stop
being silent.

## What the app *does* decode itself

Python-style re-encoding is impossible, but several formats the platform cannot
open are now handled inside the app:

| Format | Before | Now |
|---|---|---|
| **AVIF** | rejected — no AVIF decoder in Android 11 | Rust parses the ISO-BMFF container (`avif-parse`), the TV's `video/av01` decoder renders the still frame: 656×369 in **773–855 ms** |
| **RAW** (CR2, NEF, ARW, DNG, ORF, RW2, PEF, SRW, RAF, …) | rejected | Rust finds the camera-rendered JPEG preview inside the container and extracts it (bytes + EXIF orientation); the platform decoder renders it: 4000×3000 preview → **376 ms** (was 1209 ms through the scalar Rust decoder) |
| **Big JPEG** (high-megapixel, high quality) | 2528 ms for 96 MP | platform scaled decode when the image is ≥ 8 MP: **817 ms**; 12 MP phone photo **1057 ms** (was 1958 ms) |
| **HEIC/HEIF** | platform decoder | unchanged, 1440×960 in 621 ms |

Rust remains the decoder for everything the platform cannot do (PNG, GIF, WebP,
TIFF, BMP, ICO, TGA, PNM, DDS, HDR, EXR, QOI, text) and for all fallbacks.

## Measuring it yourself

```bash
# both decoders timed on the same file, one log line
adb shell am start -n dev.vaultline.tv/.MainActivity \
  --es benchimg /sdcard/Android/data/dev.vaultline.tv/files/MediaTest/img_100mp.jpg \
  --es token bench1
adb logcat -d | grep "benchimg token=bench1"
```

Example from this unit:

```
benchimg token=b100 img_100mp.jpg rust=2606ms platform=770ms
benchimg token=b12 pil_phone_12mp.jpg rust=1876ms platform=427ms
```
