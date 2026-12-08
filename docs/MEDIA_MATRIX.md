# MEDIA MATRIX — Vaultline on the TCL C06

Device: TCL C06, MStar MT5867, Android 11, 1280×720 panel, 939 MB RAM,
**armeabi-v7a only**.

Everything below was **measured on this TV** by `tools/matrix.sh`, which opens
each file through the app's direct-play hook and reads the result from logcat.
Each launch carries a unique token echoed in the log line, so no result can be
attributed to the wrong file. 41 files: 17 video, 24 image.

Legend: **OK** = reached the player's READY state and rendered a frame.
**REJECTED** = the decoder refused the stream, with the reason shown in-app.
**Silent** = video plays but that audio codec has no decoder.

## Video

| File | Video codec / profile | Bitrate | Result |
|---|---|---|---|
| `h264_baseline_1mbps.mp4` | H.264 Baseline (avc1.42C01E), 640×360 | 1 Mbps | **OK** |
| `h264_main_3mbps.mp4` | H.264 Main (4D401F), 1280×720 | 3 Mbps | **OK** |
| `h264_high_8mbps.mp4` | H.264 High (640028), 1080p30 | 8 Mbps | **OK** |
| `h264_high_20mbps.mp4` | H.264 High (640029), 1080p30 | 20 Mbps | **OK** |
| `h264_high_40mbps.mp4` | H.264 High (640032), 1080p30 | 40 Mbps | **OK** |
| `h264_60fps_20mbps.mp4` | H.264 High (64002A), 1080p60 | 20 Mbps | **OK** |
| `h264_high10_10bit.mkv` | H.264 **High 10** (6E0028), 1080p | 12 Mbps | **REJECTED** — `NO_EXCEEDS_CAPABILITIES`, 10-bit AVC has no decoder |
| `h264_high422.mkv` | H.264 **High 4:2:2** (7A0028), 1080p | 12 Mbps | **REJECTED** — same, 4:2:2 profile unsupported |
| `h264_4k_25mbps.mp4` | H.264 High, **3840×2160** | 25 Mbps | **REJECTED** — panel max is 1920×1088 |
| `hevc_main8_1080p.mkv` | HEVC Main 8-bit (hvc1.1.6.L120.90) | 8 Mbps | **OK** |
| `hevc_main10_1080p.mkv` | HEVC **Main10** (hvc1.2.4.L120.90) | 10 Mbps | **OK** — 10-bit HEVC *is* supported (`v16_hevc10.jpg`) |
| `vp9_1080p.webm` | VP9, 1080p30 | 4 Mbps | **OK** |
| `av1_720p.mp4` | AV1, 720p30 | 2 Mbps | **OK** |
| `mpeg2_1080p.ts` | MPEG-2, 1080p, MPEG-TS | 15 Mbps | **OK** |
| `mpeg4_asp.avi` | MPEG-4 ASP, 720p, **AVI** | 3 Mbps | **OK** — Media3 does read AVI |
| `h264_ac3.mkv` | H.264 High + **AC-3** 384k | 6 Mbps | **OK** |
| `h264_dts.mkv` | H.264 High + **DTS** 768k | 6 Mbps | Video **OK**, audio **Silent** — no DTS decoder on this TV |
| 7.4 GB BluRay MKV (NTFS stick) | H.264 High 8-bit + AAC/AC-3 | ~8 Mbps | **OK** (real film, `v7_playing.png`) |

### What this means

- **H.264 is fine from 1 to 40 Mbps at 1080p60** as long as it is 8-bit 4:2:0
  Baseline/Main/High. The 10-bit and 4:2:2 profiles are the only H.264 gaps, and
  they are hardware gaps.
- **HEVC Main10 plays**, which is the important 10-bit case for 4K-era releases
  downscaled to 1080p. H.264 10-bit is rare but does appear in anime encodes.
- **AV1 and VP9 decode at 1080p** on this SoC.
- **Containers**: MP4, MKV, WebM, TS and AVI all open. WMV/ASF and RealMedia have
  no extractor; the app says so instead of failing silently.
- **DTS** video plays but the audio track is skipped. There is no software DTS
  decoder in this build.

Re-encoding a 10-bit H.264 file to something this TV plays:

```
ffmpeg -i in.mkv -c:v libx264 -profile:v high -pix_fmt yuv420p -crf 18 -c:a copy out.mkv
```

## Images

| File | Format | Result |
|---|---|---|
| `img_base.jpg` | JPEG baseline 1920×1080 | **OK**, 1265 ms cold |
| `pil_progressive.jpg` | JPEG **progressive** | **OK**, 1131 ms |
| `pil_cmyk.jpg` | JPEG **CMYK** | **OK**, 1299 ms |
| `pil_phone_12mp.jpg` | JPEG 3024×4032 progressive | **OK**, 960×1280, 1958 ms |
| `img_100mp.jpg` | JPEG **12000×8000 (96 MP)** | **OK**, 1280×853, 2528 ms — DCT scaling, no refusal |
| `heic_sample.heic` | **HEIC/HEIF** (HEVC still) | **OK**, 1440×960, 621 ms, platform decoder |
| `avif_sample.avif` | **AVIF** | **OK**, 656×369, 773–855 ms — Rust parses the container, `c2.android.av1.decoder` decodes the still |
| `camera_preview.cr2` | **RAW** with 4000×3000 JPEG preview | **OK**, 960×1280 (IFD0 orientation 6), 376 ms |
| `camera_preview.nef` | **RAW** with 1600×1200 JPEG preview | **OK**, 960×1280, 567 ms |
| `no_preview.dng` | RAW with no preview | **REJECTED** with a plain message in 32 ms |
| `img_16bit.png` | PNG 16-bit/channel | **OK**, 1025 ms |
| `img_interlaced.png` | PNG interlaced | **OK**, 1053 ms |
| `pil_alpha.png` | PNG with alpha | **OK** |
| `pil_35mp.png` | PNG 35 MP | **REJECTED** with typed message — whole-decode limit is 24 MP |
| `img_anim.gif` / `pil_anim.gif` | GIF, animated | **OK** (first frame) |
| `img_lossy.webp` / `img_lossless.webp` | WebP | **OK**, ~300 ms |
| `pil_anim.webp` | Animated WebP | **OK** (first frame) |
| `img.bmp` | BMP | **OK** |
| `img.ico` | ICO | **OK** |
| `img.tga` | TGA | **OK** |
| `img.ppm` | PNM/PPM | **OK** |
| `pil_rgb.tiff` | TIFF RGB LZW | **OK** |
| `pil_16bit.tiff` | TIFF 16-bit | **OK** |
| `img.tiff` (ffmpeg) | TIFF, unusual pixel layout | **REJECTED** with a plain message — the TIFF decoder rejects this sub-format |

JPEG is decoded at a reduced scale, so resolution is not a limit (96 MP
works); the 24 MP ceiling applies only to formats that must be decoded whole
(PNG/WebP/BMP/TIFF/GIF) because 35 MP RGBA would be ~140 MB on a 939 MB TV.

### Decode speed, and which decoder does the work

Both decoders were timed on the same file on the TV (`--es benchimg`):

| File | Rust (scalar) | Platform (NEON libjpeg-turbo) | Used by the viewer |
|---|---|---|---|
| `img_100mp.jpg` 12000×8000 (96 MP) | 2606 ms | **770 ms** (sample 4) | platform, 817 ms → 1280×853 |
| `pil_phone_12mp.jpg` 3024×4032 | 1876 ms | **427 ms** (sample 2) | platform, 1057 ms → 960×1280 |

So a big JPEG is **3× faster than before** (2528 ms → 817 ms at 96 MP,
1958 ms → 1057 ms at 12 MP). The platform path is used for JPEGs of 8 MP and
above; everything else — and every fallback — stays in Rust, which is also the
only path for PNG/WebP/TIFF/AVIF-container/RAW-preview work.

RAW previews take the same route: Rust finds and extracts the embedded JPEG
(4000×3000 preview, `raw_preview`), the platform decoder renders it — 1209 ms
through the scalar Rust decoder, **376 ms** through the platform one.

AVIF is decoded by the TV's AV1 decoder (`c2.android.av1.decoder`), fed by the
Rust container parser. Android 11 has no still-image AVIF decoder, and no
pure-Rust AV1 decoder builds for 32-bit ARM (rav1d needs nightly on `arm`), so
this hybrid is the only path that works on this unit.

## Text

| File | Result |
|---|---|
| UTF-8 `.md`, `.json`, `.log`, `.txt` | Paged preview, correct glyphs incl. Tamil/Arabic |
| UTF-16 LE/BE with BOM | Decoded correctly (`v15_utf16.png`) |
| `.txt` containing binary | Refused: "This looks like a binary file, not text." |
| 3000-line log | 126 pages, paging verified (`v15_biglog_p2.png`) |
| PDF / archive / APK | Not opened as text; details sheet instead |

## Thumbnails and decode speed (measured on this TV)

All previews are 320 px, cold cache, one file at a time:

| File | Class | Time | Who produced the pixels |
|---|---|---|---|
| `img_anim.gif` | image | 79 ms | Rust |
| `img_lossy.webp` | image | 211 ms | Rust |
| `h264_high_8mbps.mp4` | video | 262 ms | platform decoder → Rust JPEG |
| `heic_sample.heic` | image | 289 ms | platform → Rust JPEG |
| `camera_preview.cr2` | RAW | 328 ms | Rust (embedded preview) |
| `hevc_main10_1080p.mkv` | video | 341 ms | platform decoder → Rust JPEG |
| `img_100mp.jpg` | image | 443 ms | platform → Rust JPEG (Rust alone: 1962 ms) |
| `pil_phone_12mp.jpg` | image | 448 ms | platform → Rust JPEG (Rust alone: 611 ms) |
| `h264_4k_25mbps.mp4` | video | no preview (was 2850 ms) | skipped: frame would decode at 4K |
| `av1_720p.mp4` | video | no preview (296 ms track probe) | skipped: software AV1 is ~1.2 s/frame |
| `avif_sample.avif` | image | 0.8-4.8 s cold, 1-4 ms cached | AV1 decoder inside 1920x1088, hidden WebView above it |
| `sample.tiff` | image | 13 ms | Rust `tiff` decode |
| `sample.mpg` | video | 530 ms | frame decoded from the track: the retriever returns nothing |
| `sample.mxf` | video | 290 ms | same |
| `mpeg4_asp.avi` | video | no preview | the track reports `video/x-unknown`, so no decoder can be opened |

Second pass over the same 12 files: **1–2 ms each** (memory LRU). Disk cache
holds one 8–20 KB JPEG per file.

### Preview policy

`MediaFormats` is the single routing table for the grid, the list and the
viewer, including the 8 MP switch to the platform JPEG decoder. A file only
gets a preview if it was measured fast on this TV: JPEG/PNG/GIF/WebP/BMP,
HEIC/HEIF, RAW with an embedded preview, AVIF, TIFF, and MP4/M4V/MOV/MKV/WebM/
TS/FLV/WMV/MPG/MXF up to 1080p. AV1 video, AVI and WMV (both report the codec as
`video/x-unknown`), and frames wider than 1920 px keep their class glyph instead.

A file that still produces no frame is remembered — the in-memory set plus a
zero-byte `<key>.none` marker beside the cached JPEGs — so a second visit (even
after a restart) answers in 1–2 ms instead of paying the decode again. Clearing
the cache in Settings forgets them too.

Full-screen viewer on the same unit:

| File | Result | Time |
|---|---|---|
| `img_100mp.jpg` | 1280×853 | 1082 ms |
| `avif_sample.avif` | 656×369 | 713 ms |
| `avif_1920x1080.avif` (generated) | 1280×720 | 1346 ms |
| `7904913070_avif.avif` (4000×6000) | refused: decoder max 1920×1088 | 335 ms (was 2618 ms, generic message) |
| `7904913070_avif.jpg` (the same picture as JPEG) | 853×1280 | 667 ms |
| `7904913070_avif.avif` 4000×6000, hidden WebView, first in a session | 853×1280 | 7798 ms |
| the same AVIF, hidden WebView, next two opens | 853×1280 | 1481 ms, 673 ms |
| `camera_preview.cr2` | 960×1280 | 366 ms |

The 96 MP file is the slowest photo on the unit and sits at about one second;
the same file needed 2.5 s before the platform fast path was added.

**AVIF has a decoder size ceiling, and one fallback past it.** Both AV1 decoders
on this TV declare `<Limit name="size" ... max="1920x1088"/>`, so an AVIF
larger than that cannot be decoded by hardware, and there is no pure-Rust AV1
decoder for 32-bit ARM. Measured: 1920×1080 decodes (1346 ms), 2048×1536 and
4000×6000 do not. The viewer checks the container's `ispe` size against the
decoder's advertised limit and refuses the file in 0.1–0.3 s with the size, the
limit and the `ffmpeg` line, instead of spending ~2 s inside
`OMX.MS.AV1.Decoder` and then showing a generic error.

After that refusal the viewer hands the file to a hidden in-app WebView
(`com.google.android.webview 158.0.8127.92`), where Chromium decodes it in
software: the 4000×6000 file opens at 853×1280 in **7798 ms** on the first use
in a session and **673–1481 ms** afterwards. That rescue is not free: PSS goes
from **51.9 MB** (app on a folder, no WebView) to **104.7 MB**, and the Chromium
sandboxed renderer stays resident after the WebView is destroyed, so the memory
returns only when Android reclaims that cached process. A truncated AVIF does
not produce an error through this path — Chromium decodes the bytes it has and
shows a partial picture (2 KB of a 2.5 MB file opened in 0.7 s).

## Subtitles

Sidecar `.srt` / `.ass` / `.vtt` load with the video. Embedded tracks and
PGS/VobSub are not implemented.

## Reproducing

```bash
tools/make_images.py            # image fixtures (Pillow)
tools/matrix.sh                 # runs every file in MediaTest, writes recon/matrix.txt
```

The video fixtures are produced by the ffmpeg commands embedded in the run log;
`samples` are 3–4 s clips so the matrix takes about five minutes on the TV.
