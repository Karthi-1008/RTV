<div align="center">

<img src="docs/assets/hero.svg" alt="Vaultline: a D-pad-first file manager for Android TV. An animated TV shows the folder grid while a focus ring hops between folders." width="100%">

<img src="docs/assets/tagline.svg" alt="10,000 entries listed in 128 ms. 96 MP JPEG on screen in 0.8 s. Every action reachable with arrows and OK. 24 MP AVIF in 1.1 s, down from 7.8 s." width="100%">

<br>

[![Android TV](https://img.shields.io/badge/Android_TV-API_29%2B-E0A458?style=flat-square&labelColor=0C0D0F&logo=android&logoColor=E0A458)](#target-hardware)
[![Rust core](https://img.shields.io/badge/core-Rust-E0A458?style=flat-square&labelColor=0C0D0F&logo=rust&logoColor=E0A458)](#architecture)
[![Kotlin + Compose](https://img.shields.io/badge/shell-Kotlin_%2B_Compose-E0A458?style=flat-square&labelColor=0C0D0F&logo=kotlin&logoColor=E0A458)](#architecture)
[![Verified on](https://img.shields.io/badge/verified_on-TCL_C06-E0A458?style=flat-square&labelColor=0C0D0F)](#target-hardware)
[![APK](https://img.shields.io/badge/APK-9.5_MB-E0A458?style=flat-square&labelColor=0C0D0F)](#performance)
[![License](https://img.shields.io/badge/license-Apache--2.0-E0A458?style=flat-square&labelColor=0C0D0F)](#license)

<br>

**[What it does](#what-it-does)** &nbsp;·&nbsp;
**[See it run](#see-it-run)** &nbsp;·&nbsp;
**[Controls](#controls)** &nbsp;·&nbsp;
**[Formats](#formats)** &nbsp;·&nbsp;
**[Performance](#performance)** &nbsp;·&nbsp;
**[AVIF](#avif-chromiums-own-decoder)** &nbsp;·&nbsp;
**[Architecture](#architecture)** &nbsp;·&nbsp;
**[Build](#build-and-install)** &nbsp;·&nbsp;
**[Roadmap](#roadmap)**

</div>

<br>

Vaultline browses, previews and plays files on cheap Android TVs, the ones with
1 GB of RAM, a 32-bit userspace and a remote that never sends a MENU key. It treats
those limits as the spec. Listing, sorting and decoding live in a Rust core behind
one panic-contained JNI surface; Kotlin only does what Android insists on.

It is built and verified against a **TCL C06** (MStar MT5867, Android 11, 720p,
1 GB RAM). Every number in this README was measured on that TV.

<img src="docs/assets/divider.svg" alt="" width="100%">

## What it does

<img src="docs/assets/features.svg" alt="Six feature cards: D-pad first, previews everywhere, viewer up to 96 megapixels, hardware playback, honest errors, Rust core." width="100%">

<details>
<summary><b>The full list of what works today</b></summary>

<br>

- Browses internal storage and OS-mounted USB volumes at real paths.
- Grid and dense list modes, natural sorting, sort by name, size, date or type.
- Custom TV focus ring and an on-screen **D-pad action bar** (UP, SORT, ORDER,
  LAYOUT, RESCAN, SETTINGS). The remote's MENU key is optional: every action is
  reachable with arrows and OK, because many TV remotes never send `KEYCODE_MENU`.
- **Thumbnails** in grid and list for every format this TV can decode: JPEG, PNG,
  GIF, WebP, BMP, TIFF, HEIC/HEIF, camera RAW, AVIF, and
  MP4/M4V/MOV/MKV/WebM/TS/FLV/MPG/MXF up to 1080p. AV1 video and frames wider
  than 1920 px keep their class glyph, because each costs a second or more per
  cell on this SoC. `MediaFormats` is the single table that decides, for the grid,
  the list and the viewer alike (including the 8 MP switch to the platform JPEG
  decoder). Previews are cached in memory and on disk. A file that produces no
  preview is remembered, so it answers in 1–2 ms next time. After the visible
  cells, a background pass warms the next ~48 previews.
- **Settings page**: layout, sort, order, thumbnails on or off, photo detail
  (960 / 1280 / 1600 px), fast JPEG path, thumbnail quality, video resume, timing
  strip, cache size and clear, reset. Values apply immediately and survive restarts.
- Real metadata: size, date, filesystem type, free space, read-only state.
- **Image viewer, up to 96 MP.** JPEG of any resolution opens at a reduced scale
  (96 MP in 0.8 s, 12 MP in 1.1 s), including progressive and CMYK. PNG, GIF, WebP,
  BMP, TIFF, ICO, TGA and PNM up to 24 MP. HEIC through the platform decoder.
  **AVIF drawn by the WebView's own decoder**, 24 MP in 1.1 s with no AV1 size
  ceiling. **Camera RAW** (CR2, NEF, ARW, DNG, ORF, RW2 and more) from the JPEG
  preview inside the container. EXIF orientation. D-pad zoom, pan, next and previous.
- **Text preview** for `.txt`, `.md`, `.json`, `.log`, `.csv`, `.srt`, source code
  and similar: UTF-8 / UTF-16 detection, paging, binary files refused with a reason.
- **Documents as text**: DOCX, XLSX, PPTX, ODT, ODS, ODP, EPUB, RTF, HTML and the
  old binary DOC/XLS/PPT open in the text viewer; headings, lists and tables are
  kept, spreadsheets become one table per sheet. **PDF** opens in its own viewer,
  one page at a time through the platform's renderer.
- **Video and audio** through Media3 on the TV's hardware decoder: resume position,
  10-second seek, sidecar `.srt` / `.ass` / `.vtt` subtitles, and a specific message
  when the TV lacks a decoder. Full table in [`docs/MEDIA_MATRIX.md`](docs/MEDIA_MATRIX.md).
- Files this TV genuinely cannot decode are named as such, and
  [`tools/convert-for-tv.sh`](#cannot-play-it-convert-it) converts them.
- All-files-access onboarding, including the adb fallback for TVs whose Settings
  app has no such screen.

</details>

> [!NOTE]
> [`STATUS.md`](STATUS.md) lists what is **not** built yet, with no optimism applied.
> The [roadmap](#roadmap) below is the short version.

<img src="docs/assets/divider.svg" alt="" width="100%">

## See it run

Real captures from the TV, not mockups.

<div align="center">

<img src="docs/assets/walkthrough.gif" alt="Walkthrough of Vaultline on the TV: browsing storage, the actions menu, list mode, media glyphs, a 10,000-file folder, the image viewer, the text viewer and a codec error." width="88%">

</div>

<br>

<table>
<tr>
<td width="50%" align="center"><img src="docs/assets/screens/browse.png" alt="Browse screen with the storage rail and a grid of folders, one focused with a copper ring."><br><sub><b>Browse</b> · storage rail, focus ring, real free space</sub></td>
<td width="50%" align="center"><img src="docs/assets/screens/media-grid.png" alt="Grid of media files with typed glyphs and previews."><br><sub><b>Media grid</b> · typed glyphs, previews fill in as they decode</sub></td>
</tr>
<tr>
<td width="50%" align="center"><img src="docs/assets/screens/list-actions.png" alt="Dense list mode with the actions panel open."><br><sub><b>List and actions</b> · Tamil, Arabic and emoji names stay readable</sub></td>
<td width="50%" align="center"><img src="docs/assets/screens/image-viewer.png" alt="Image viewer with the details panel showing decoded size, source and zoom."><br><sub><b>Image viewer</b> · DETAILS shows decoded size, source and zoom</sub></td>
</tr>
<tr>
<td width="50%" align="center"><img src="docs/assets/screens/text-viewer.png" alt="Paged text viewer."><br><sub><b>Text viewer</b> · UTF-8 and UTF-16, paged, binary refused</sub></td>
<td width="50%" align="center"><img src="docs/assets/screens/honest-error.png" alt="Error message naming the unsupported 10-bit H.264 stream."><br><sub><b>Honest errors</b> · names the stream the TV cannot decode</sub></td>
</tr>
</table>

<img src="docs/assets/divider.svg" alt="" width="100%">

## Controls

<img src="docs/assets/controls.svg" alt="A TV remote with a D-pad next to the on-screen action bars of the browser, the image viewer and the video player, with focus stepping across each button." width="100%">

Every action sits in an on-screen bar you reach with the arrow keys. MENU still
works, but nothing depends on it.

<img src="docs/assets/divider.svg" alt="" width="100%">

## Formats

<img src="docs/assets/formats.svg" alt="Supported, partial and unsupported formats grouped by images, video frames, playback and text, plus the convert-for-tv pipeline." width="100%">

<details>
<summary><b>Limits worth knowing</b></summary>

<br>

- **JPEG** has no size ceiling: it decodes at a reduced DCT scale. Above 8 MP the
  platform decoder takes over because it is faster there.
- **PNG, GIF, WebP, BMP, TIFF** decode whole, so they are capped at 24 MP and refused
  with a typed message above that.
- **RAW** is shown from its embedded camera JPEG, the picture the camera's own LCD
  shows. Full demosaic would need far more RAM than this TV has.
- **AVI and WMV** play (AVI) or are refused with a reason (WMV), but get no thumbnail:
  they report `video/x-unknown` to the platform extractor.
- **Documents are reading views, not layout:** no fonts, images, comments or page
  breaks. Spreadsheets show the first 3000 rows and 60 columns per sheet. PDF has
  no text selection and no grid thumbnail.
- **Not supported:** JPEG XL, JPEG 2000, SVG. HDR tone mapping. Track picker and
  subtitle delay. The full list is in [`STATUS.md`](STATUS.md#explicit-gaps-do-not-assume-these-work).

</details>

### Cannot play it? Convert it

Some streams have no decoder on this TV: 10-bit H.264, **High 4:2:2**, anything above
1080p, DTS and TrueHD audio, WMV and RealMedia. The app names the stream at fault and,
for High 4:2:2 and 4:4:4, prints the command to run. Conversion runs on any machine
with ffmpeg (PC, Mac, Linux, Termux), because a software decoder cannot keep up on one
ARMv7 core:

```bash
tools/convert-for-tv.sh movie.mkv           # -> movie.tv.mp4
tools/convert-for-tv.sh movie.mkv out.mp4   # explicit output name
tools/convert-for-tv.sh /path/to/folder     # every video in the folder
HW=1 tools/convert-for-tv.sh clip.mxf       # GPU encoder if available (faster)
PRESET=fast CRF=21 tools/convert-for-tv.sh long.mkv   # speed and quality knobs
```

The output is **H.264 High, 8-bit 4:2:0, at most 1920×1080, original frame rate and
BT.709 tags kept, AAC stereo**, with the index at the front of the MP4. Files already
named `*.tv.mp4` are skipped and existing outputs are never overwritten. A 1080p50
High 4:2:2 10-bit file converts to High / yuv420p / 1920×1080 / 50 fps, and converted
10-bit H.264 and 4K files were verified playing on the TV. Reasoning in
[`docs/COMPATIBILITY.md`](docs/COMPATIBILITY.md).

<img src="docs/assets/divider.svg" alt="" width="100%">

## Performance

<img src="docs/assets/perf.svg" alt="Bar chart of cold preview latency on the TCL C06: JPEG 110 ms, PNG 120, WebP 116, GIF 208, NEF 145, CR2 442, H.264 299 to 402, HEVC 346, MXF 290, MPG 530, 96 MP JPEG 443, AVIF 0.8 to 4.8 seconds." width="100%">

| Metric | Measured |
|---|---|
| Directory listing, 10,000 entries, names only | **128 ms** median (native core; raw `readdir` floor is 88.5 ms) |
| Same listing end-to-end in the app | 252–340 ms wall, **over the 200 ms budget** and tracked as the top roadmap item |
| 96 MP JPEG in the viewer | **0.8 s** (reduced-scale decode) |
| 12 MP JPEG in the viewer | 1.1 s |
| 20 MP camera JPEG, EXIF-rotated | 869 ms |
| Camera RAW from its embedded preview | CR2 376 ms, NEF 567 ms |
| App cold first frame | ~0.99 s (baseline profile not generated yet) |
| Memory | 55.5 MB PSS idle, 87.2 MB with a 100 MP JPEG open, ~69 MB after browsing 10k entries |
| Release APK from `tools/build.sh`, all three ABIs | 9.5 MB (9,972,361 bytes) |

> [!NOTE]
> The 10k listing was 392 ms until the per-comparison lowercase in the sort was
> replaced by an allocation-free byte-wise natural comparator. The disk was never
> the slow part.

<details>
<summary><b>Reproduce these numbers</b></summary>

<br>

```bash
cargo test --workspace          # host unit tests (sort, classify, errors, sizes)
cargo clippy --workspace -- -D warnings
```

Both image decoders timed on the same file:

```bash
adb shell am start -n dev.vaultline.tv/.MainActivity \
  --es benchimg /sdcard/Android/data/dev.vaultline.tv/files/MediaTest/img_100mp.jpg \
  --es token bench1
adb logcat -d | grep "benchimg token=bench1"
```

Thumbnail pipeline timing, cold pass and warm pass, one log line per file:

```bash
adb shell am start -n dev.vaultline.tv/.MainActivity \
  --es thumbs /sdcard/Android/data/dev.vaultline.tv/files/ThumbTest --es token t1
adb logcat -d | grep "thumb token=t1"
```

On-device listing benchmark, running the real core on the TV including FUSE and NTFS:

```bash
cargo ndk --platform 29 -t armv7-linux-androideabi build --release --bin vaultline-bench
adb push target/armv7-linux-androideabi/release/vaultline-bench /data/local/tmp/
adb shell chmod 755 /data/local/tmp/vaultline-bench
adb shell /data/local/tmp/vaultline-bench /sdcard/Android/data/dev.vaultline.tv/files/bench10k 7
```

</details>

<img src="docs/assets/divider.svg" alt="" width="100%">

## AVIF: Chromium's own decoder

<img src="docs/assets/avif-race.svg" alt="Two bars race for a 4000 by 6000 AVIF. The old canvas path takes 7,798 ms. The new WebView image path takes 1,084 ms, 7.2 times faster." width="100%">

The viewer hands the file to a WebView `<img>` and lets Chromium's decoder paint it.
There is no AV1 bitstream extraction, no YUV conversion, no canvas, no WebP re-encode
and no bitmap of our own, so there is no 1920×1088 ceiling either. The 4000×6000 sample
went from **7,798 ms** to **1,084 ms** (987 / 1,083 / 1,084 ms across three fresh
launches, 175 ms on a reopen), and peak memory fell from 104.7 MB to 90.3 MB.

| Where | Who decodes | Why |
|---|---|---|
| Full-screen viewer, AVIF | **`WebPhoto`**, the WebView page's `<img>` | Fastest measured path, no size ceiling, nothing crosses the JavaScript bridge |
| Grid and list previews, AVIF | `AvifStill` (AV1 decoder) under 1920×1088, else `HiddenWebAvif` | A preview needs a real `Bitmap` to encode into the cache |
| Everything else | `decodeAny` in `ImageViewer` | Untouched: platform JPEG above 8 MP, Rust below, HEIC through the platform, RAW from its preview |

<details>
<summary><b>The whole viewer page, and the safety rules around it</b></summary>

<br>

The page is the gallery: black, one `<img>`, `object-fit: contain`.

```html
<style>
  html, body { margin: 0; background: #000; overflow: hidden; }
  #viewer { position: fixed; top: 0; right: 0; bottom: 0; left: 0; overflow: hidden; }
  #img { position: absolute; top: 0; left: 0; object-fit: contain;
         display: block; transform-origin: center center; }
</style>
<div id="viewer"><img id="img" alt=""></div>
```

- **Sized in pixels, not percentages.** `fit()` sets the image size from the container
  on load, on resize and before every show. `height: 100%` and `100vh` both collapsed
  to a 0 px box in this WebView.
- **The bytes never touch JavaScript.** `shouldInterceptRequest` answers one path with a
  `FileInputStream` served as `image/avif`. No base64, no blob, no bridge payload.
- **No network, no new permission.** The manifest has no `INTERNET`. Every request other
  than the one file gets an empty 404. JavaScript only sees a random per-request id.
- **One WebView, released when idle.** Destroyed 20 s after the viewer closes, on
  low-memory trims, and whenever a decode times out. A dead renderer returns `true`
  from `onRenderProcessGone` instead of crashing the app.
- **D-pad stays in Compose.** The WebView is not focusable, so arrows, OK and BACK keep
  working, and the zoom and pan are a CSS transform on the `<img>`.

The full write-up, with the headless thumbnail path, the complete `HiddenWebAvif.kt`
listing, the on-TV verification checklist and the limits stated plainly, is in
**[`docs/AVIF.md`](docs/AVIF.md)**.

</details>

<img src="docs/assets/divider.svg" alt="" width="100%">

## Architecture

<img src="docs/assets/architecture.svg" alt="Three layers: a Kotlin shell with Compose UI, Media3, thumbnail store and WebView paths; one JNI surface called vaultline-ffi; and a Rust core of vfs, fs and image crates. The shell also calls Android MediaCodec, WebView, BitmapFactory and storage volumes." width="100%">

| Crate | What it owns |
|---|---|
| `vaultline-vfs` | `VirtualFs` trait, the OS-backed implementation, mount filesystem type |
| `vaultline-fs` | classify, natural sort, listing, search, size formatting |
| `vaultline-image` | bounded image decode, RAW preview extraction, AVIF container |
| `vaultline-ffi` | the only JNI surface, with `catch_unwind` on every entry point |
| `vaultline-bench` | on-device benchmark binary |

The decisions behind it are written down as ADRs:

| ADR | Decision |
|---|---|
| [ADR-001](docs/ADR-001-ui-layer.md) | Kotlin shell with a custom Compose TV surface |
| [ADR-002](docs/ADR-002-ffi.md) | Plain JNI with JSON payloads for listings and typed binary packing for pixels |
| [ADR-003](docs/ADR-003-build.md) | cargo-ndk and the Gradle wrapper, fat LTO, R8 and resource shrinking |

### Target hardware

| | |
|---|---|
| Device | TCL Smart TV `C06` (`C06_2K_GB`) |
| SoC | MStar MT5867, 4× Cortex-A55 running in **32-bit** mode (`armeabi-v7a` only) |
| Android | 11 (API 30), Vaultline's `minSdk` is 29 |
| Memory | 939 MB total, `low_ram=true`, 512 MB Java heap |
| Panel | 720p, 213 dpi |
| WebView | `com.google.android.webview 158.0.8127.92` |
| USB | NTFS through the kernel, read-only. The kernel has no exFAT. |

The arm64 and x86_64 builds exist for other devices and the emulator. Raw measurements
are in [`docs/DEVICE_REPORT.md`](docs/DEVICE_REPORT.md).

<img src="docs/assets/divider.svg" alt="" width="100%">

## Build and install

You need Rust stable with the three Android targets, NDK 26.1, Android SDK 34, JDK 17,
adb and a connected TV.

```bash
# one command: Rust core -> signed release APK
./tools/build.sh

# build, install, launch, screenshot on the TV
ANDROID_SERIAL=192.168.0.9:5555 ./tools/run.sh
```

| Variable | Meaning |
|---|---|
| `TARGETS` | Space-separated ABIs, default `armeabi-v7a arm64-v8a x86_64` |
| `ANDROID_SERIAL` | adb serial of the TV |
| `ANDROID_NDK_HOME` | NDK path if not under the default SDK |

<details>
<summary><b>First-time setup: dev keystore, storage access, deep links</b></summary>

<br>

The dev keystore is intentionally **not** committed. Create it once (the build reads it
from `android/app/vaultline-dev.jks`):

```bash
keytool -genkeypair -keystore android/app/vaultline-dev.jks \
  -storepass vaultline -keypass vaultline -alias vaultline \
  -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Vaultline Dev"
```

The first install needs storage access. The app also offers a setup screen that tries
the system settings route first.

```bash
adb shell appops set --uid dev.vaultline.tv MANAGE_EXTERNAL_STORAGE allow
```

Open a folder directly (used by QA and deep links):

```bash
adb shell am start -n dev.vaultline.tv/.MainActivity --es path /storage/3410D3CE10D394E8
```

</details>

<img src="docs/assets/divider.svg" alt="" width="100%">

## Roadmap

<img src="docs/assets/roadmap.svg" alt="Phases P0 to P7. Recon and Foundations are done. Browse, Images, Video and Polish are partial. Raw USB and File operations are not started. Next up: listing under 200 ms, search UI, Tier 2 USB, file operations." width="100%">

Phase state is taken straight from [`STATUS.md`](STATUS.md). "Partial" means usable today
with the gaps listed there: no search UI yet, no baseline profile, no TalkBack labels,
no 1-hour soak, no HDR tone mapping.

<img src="docs/assets/divider.svg" alt="" width="100%">

## Repository layout

```
crates/
  vaultline-vfs/    VirtualFs trait + OS-backed implementation, mount fs type
  vaultline-fs/     classify, natural sort, listing, search, size formatting
  vaultline-image/  bounded image decode, RAW preview extraction, AVIF container
  vaultline-ffi/    the only JNI surface, panic-contained
  vaultline-bench/  on-device benchmark binary
android/app/        Kotlin shell: Activity, storage, Media3, Compose UI
                    (AvifStill.kt drives the platform AV1 decoder;
                     WebPhoto.kt draws AVIF in the viewer through a WebView <img>;
                     HiddenWebAvif.kt is the headless WebView for AVIF previews;
                     ThumbnailStore.kt is the memory + disk preview cache;
                     SettingsScreen.kt / ActionBar.kt are the settings and action bar)
docs/               device report, ADRs, MEDIA_MATRIX, COMPATIBILITY, AVIF
  assets/           README visuals (generated, see below)
recon/              raw device dumps and TV screenshots
tools/              build.sh, run.sh, convert-for-tv.sh, matrix.sh,
                    make_images.py, make_raw.py, check_grid_pixels.py,
                    make_readme_assets.py, make_readme_screens.py
```

| Doc | What is in it |
|---|---|
| [`STATUS.md`](STATUS.md) | What is verified, what is measured, what is not built |
| [`docs/DEVICE_REPORT.md`](docs/DEVICE_REPORT.md) | The TV: SoC, memory, codecs, storage |
| [`docs/MEDIA_MATRIX.md`](docs/MEDIA_MATRIX.md) | 41-file codec, profile and bitrate matrix measured on the TV |
| [`docs/COMPATIBILITY.md`](docs/COMPATIBILITY.md) | Why some streams cannot play, and the conversion route |
| [`docs/AVIF.md`](docs/AVIF.md) | The AVIF design, code, checklist and limits |

<details>
<summary><b>Regenerating the README visuals</b></summary>

<br>

The animated SVGs, the framed screenshots and the walkthrough GIF are generated, so a
changed measurement is a one-line edit:

```bash
pip install fonttools brotli pillow
python3 tools/make_readme_assets.py    # docs/assets/*.svg
python3 tools/make_readme_screens.py   # docs/assets/screens/*.png and walkthrough.gif
```

The SVGs embed a subset of IBM Plex, use no scripts or external requests, and turn off
all motion under `prefers-reduced-motion`.

</details>

<img src="docs/assets/divider.svg" alt="" width="100%">

## License

Apache-2.0 for this repository. Third-party notices and patent caveats are in
[`NOTICE.md`](NOTICE.md). IBM Plex Sans Condensed and IBM Plex Mono are bundled under
the SIL Open Font License 1.1.

<br>

<img src="docs/assets/footer.svg" alt="Vaultline: browse, preview and play from the couch. Apache-2.0." width="100%">
