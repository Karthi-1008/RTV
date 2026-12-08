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

### The "H.264 profile (High 122)" error

`avc1.7A002A` means H.264 profile 122 (0x7A) = **High 4:2:2**, level 4.2.
`10bit Luma, 10bit Chroma` in the log line confirms 10-bit. This is typical
camera/broadcast output (Sony XAVC, Canon, Panasonic, ProRes-class intra
H.264). The TV's decoder reports `NO_EXCEEDS_CAPABILITIES`, so the file cannot
play as it is. Software decoding in the app was ruled out: 1080p50 4:2:2 10-bit
at 50–150 Mbps is several times beyond one 1.2 GHz ARMv7 core. Fix:

```bash
tools/convert-for-tv.sh clip.mxf            # one file
tools/convert-for-tv.sh /path/to/folder     # whole folder
HW=1 tools/convert-for-tv.sh clip.mxf       # use GPU encoder if present
PRESET=fast CRF=21 tools/convert-for-tv.sh long_file.mkv
```

Verified (1080p50 High 4:2:2 10-bit input): output is H.264 High, yuv420p,
1920×1080, 50 fps, BT.709 tags kept, AAC stereo.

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
| **AVIF** | rejected — no AVIF decoder in Android 11 | **Viewer:** the file goes to a WebView `<img>` (Chromium 158), which decodes and paints it: 4000×6000 in **987–1084 ms** cold and **175 ms** warm, **90.3 MB** PSS with the picture open. No size ceiling — the TV's AV1 decoders stop at 1920×1088 and it no longer matters. **Previews:** Rust parses the ISO-BMFF container (`avif-parse`) and the TV's `video/av01` decoder renders the still under that limit (656×369 in 773–855 ms); above it a shared headless WebView does (1–4.8 s), cached as JPEG |
| **RAW** (CR2, NEF, ARW, DNG, ORF, RW2, PEF, SRW, RAF, …) | rejected | Rust finds the camera-rendered JPEG preview inside the container and extracts it (bytes + EXIF orientation); the platform decoder renders it: 4000×3000 preview → **376 ms** (was 1209 ms through the scalar Rust decoder) |
| **Big JPEG** (high-megapixel, high quality) | 2528 ms for 96 MP | platform scaled decode when the image is ≥ 8 MP: **817 ms**; 12 MP phone photo **1057 ms** (was 1958 ms) |
| **HEIC/HEIF** | platform decoder | unchanged, 1440×960 in 621 ms |

Rust remains the decoder for everything the platform cannot do (PNG, GIF, WebP,
TIFF, BMP, ICO, TGA, PNM, DDS, HDR, EXR, QOI, text) and for all fallbacks.

## Previews: who decodes and who encodes

The grid and the list show a 320 px preview for the formats measured fast on
this TV (JPEG/PNG/GIF/WebP/BMP, HEIC/HEIF, RAW, video up to 1080p); the slow or
impossible ones keep a class glyph and cost nothing. `MediaFormats` is the one
routing table for previews and the viewer. The pipeline is Rust-first, with two
measured exceptions.

| Step | Owner | Why |
|---|---|---|
| Image decode + scale | **Rust** (`thumbnail`) | one JNI call returns finished pixels |
| JPEG encode of every cache entry | **Rust** (`encode_rgb` / `encode_argb`) | one encoder, one output format, ~8–20 KB per preview |
| Remote orientation | **Rust** reads EXIF, never decodes pixels | BitmapFactory ignores EXIF |
| Photos ≥ 8 MP | platform NEON JPEG decoder, then Rust encodes | measured 2.5–4× faster: a 96 MP preview is 443 ms instead of 1962 ms |
| Video frames | platform hardware decoder (`MediaMetadataRetriever`) | there is no software H.264/HEVC/AV1 decoder on this SoC that runs at any useful speed; the pixels are still encoded to JPEG by Rust |
| AVIF | Rust parses the container, the TV's AV1 decoder renders it | Android 11 has no AVIF still decoder |

Caching is two layers: an in-memory bitmap LRU (10 MB) and one JPEG per file
under `cacheDir/thumbs` (capped at 192 MB, trimmed oldest-first). A warm
scroll-back is 1–2 ms per tile. A file that produces no frame is remembered in
memory and as a zero-byte `<key>.none` marker, so it also answers in 1–2 ms on
the next visit, even after a restart.

### Measured on the TV (cold cache, 320 px)

```
img_100mp.jpg        443 ms   platform decode -> rust encode   (was 1962 ms)
pil_phone_12mp.jpg   448 ms   platform decode -> rust encode   (was 611 ms)
camera_preview.cr2   442 ms   rust (embedded JPEG preview)
gif / webp / png     116-208 ms rust
h264_high_8mbps     299-402 ms platform (video frame)
hevc_main10_1080p   346 ms   platform (video frame)
h264_4k_25mbps        —      skipped: frame would decode at 4K (was 2850 ms)
av1_720p.mp4          —      skipped after a 296 ms track probe (AV1 is ~1.2 s/frame)
avif_sample.avif     0.8-4.8 s  preview: AV1 decoder, or the hidden WebView above 1920x1088
                                 viewer: WebView <img>, 1.1 s for a 24 MP file
sample.tiff             13 ms  rust
sample.mpg             530 ms  decoded from the track (the retriever returns nothing)
sample.mxf             290 ms  same
mpeg4_asp.avi         —      codec id is video/x-unknown: glyph placeholder
```

The same files in the second pass: **1–2 ms each** (memory LRU, or the
remembered no-preview answer).

### What is still slow, and why not "just decode in Rust"

Realtime software video decoding does not exist on this hardware: a scalar
H.264/HEVC/AV1 decoder at 1080p on a 1.2 GHz ARMv7 core is an order of magnitude
short of 30 fps, and the TV has 939 MB of RAM with `low_ram=true`. The hardware
decoder is used for playback and for the single frames that become thumbnails;
Rust owns everything else. Video decoding "in Rust" would make playback worse,
not better.

While a photo or video is open full screen, preview requests are paused so the
grid behind it cannot steal CPU from the thing being watched.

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
