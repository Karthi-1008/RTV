# Vaultline — architecture and working brief for Claude

This document is the complete engineering brief for the Vaultline project. Read it
before you change code. It explains what the app is, the device it must run on, how
the layers fit together, the exact native (JNI) contract, the rules that must not
break, and where each kind of change belongs.

`README.md` (also in this archive) is the product description for humans. This file
is the one to trust when you write code.

---

## 1. What the project is

**Vaultline** is a file browser, image viewer, video player and text preview for cheap
Android TVs. It browses real filesystem paths (internal storage and OS-mounted USB),
shows previews in a grid or a dense list, opens images up to 96 megapixels, and plays
video through the TV's hardware decoder.

Two layers:

| Layer | Language | Owns |
|---|---|---|
| `android/` | Kotlin + Jetpack Compose + Media3 | Activity, permissions, volumes, UI, focus, video playback, WebView paths, thumbnail cache |
| `crates/` | Rust (no `unsafe`, except the JNI exports) | Directory listing, natural sort, classification, text preview, image decode, RAW preview extraction, AVIF container parse, JPEG thumbnail encode |

The split exists because listing, sorting and decoding are the expensive parts on a
1 GB RAM, 32-bit ARMv7 TV. Rust does them with bounded memory; Kotlin only does what
Android forces it to do (Media3, MediaCodec, WebView, BitmapFactory, StorageManager).

App id: `dev.vaultline.tv`. Kotlin packages: `dev.vaultline.core` (JNI only) and
`dev.vaultline.tv.{data,core,ui}`.

---

## 2. Target hardware (this is the spec, not a note)

| | |
|---|---|
| Device | TCL C06 (`C06_2K_GB`), a real unit used for every measurement |
| SoC | MStar MT5867, 4× Cortex-A55 running in **32-bit** mode, `armeabi-v7a` only |
| Android | 11 (API 30); app `minSdk` 29, `targetSdk` 34 |
| Memory | 939 MB total, `low_ram=true`, 512 MB Java heap; app sits at ~55 MB PSS idle |
| Panel | 720p, 213 dpi, viewed from ~3 m |
| Remote | D-pad + OK + BACK. **Many remotes never send MENU**, so no action may depend on it |
| USB | NTFS through the kernel, **read-only**. Kernel has no exFAT |
| WebView | Chromium 158 (`com.google.android.webview`) |

Consequences you must design around:

1. Every list, decode and preview must be bounded in memory and time.
2. Nothing heavy may run on the main thread.
3. The UI must be fully usable with arrows, OK and BACK only.
4. Errors must name the cause in plain words; a raw exception dump is a bug.
5. Cold preview target is under ~0.5 s per cell; a format that needs ~1 s per cell
   gets no preview at all (it keeps its class glyph) but still opens in the viewer.

---

## 3. Repository map

```
Cargo.toml                     Rust workspace (6 crates, release: fat LTO, panic=unwind)
crates/
  vaultline-vfs/               VirtualFs trait + OsFs + /proc/mounts fs type
  vaultline-fs/                classify, natural sort, listing, search, text preview, sizes,
                               docs/ (OOXML, ODF, EPUB, RTF, legacy Office → text), ops.rs
  vaultline-image/             bounded decode, RAW preview, AVIF container, JPEG thumb encode,
                               JXL/JP2 (extra.rs)
  vaultline-info/              MediaInfo-style report: header parsing for images, video,
                               audio, documents, archives (no decoding)
  vaultline-ffi/               the ONLY JNI surface; every entry in catch_unwind
  vaultline-bench/             on-device listing benchmark binary
android/
  settings.gradle.kts          rootProject "Vaultline", module ":app"
  build.gradle.kts             AGP 8.5.2, Kotlin 2.0.21, Compose plugin
  app/build.gradle.kts         compileSdk 34, minSdk 29, ndk 26.1, ABIs v7a/arm64/x86_64,
                               release: R8 + resource shrink, dev keystore
  app/src/main/AndroidManifest.xml
  app/src/main/java/dev/vaultline/
    core/NativeBridge.kt       JNI declarations (names are load-bearing)
    tv/MainActivity.kt         entry point, deep-link extras, memory callbacks
    tv/data/                   Model.kt, Settings.kt, StorageRepository.kt
    tv/core/                   MediaFormats, ThumbnailStore, AvifStill, WebPhoto,
                               HiddenWebAvif, VideoFrame, Yuv420, ImageBench, ThumbBench
    tv/ui/                     BrowserScreen, ImageViewer, VideoPlayer, TextViewer,
                               PdfViewer, FileInfoPanel, SettingsScreen, Onboarding,
                               ActionBar, Components, Glyphs, Thumbs, VaultDesign
  app/src/main/res/            values (colors, strings, styles), launcher icon
docs/                          ADRs, AVIF, COMPATIBILITY, DEVICE_REPORT, MEDIA_MATRIX
tools/                         build.sh, run.sh, convert-for-tv.sh
```

---

## 4. Build, test, install

Requirements: Rust stable + Android targets, NDK 26.1, Android SDK 34, JDK 17, adb.

```bash
cargo test --workspace                 # host unit tests
cargo clippy --workspace -- -D warnings
./tools/build.sh                       # Rust .so -> signed release APK
ANDROID_SERIAL=<ip:port> ./tools/run.sh   # build, install, launch, screenshot
```

The dev keystore is not committed. Create it once:

```bash
keytool -genkeypair -keystore android/app/vaultline-dev.jks \
  -storepass vaultline -keypass vaultline -alias vaultline \
  -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Vaultline Dev"
```

Storage access:

```bash
adb shell appops set --uid dev.vaultline.tv MANAGE_EXTERNAL_STORAGE allow
```

QA deep links (`MainActivity` extras, all optional):

```bash
adb shell am start -n dev.vaultline.tv/.MainActivity --es path /storage/XXXX-XXXX
adb shell am start -n dev.vaultline.tv/.MainActivity --es play /sdcard/clip.mp4
adb shell am start -n dev.vaultline.tv/.MainActivity --es screen settings
adb shell am start -n dev.vaultline.tv/.MainActivity --es benchimg /sdcard/x.jpg --es token t1
adb shell am start -n dev.vaultline.tv/.MainActivity --es thumbs /sdcard/thumbs --es token t1
```

`--es token` is echoed in logcat so two QA runs cannot be confused.

---

## 5. Architecture in one picture

```
┌──────────────────────────── Kotlin shell (android/) ───────────────────────────┐
│ MainActivity                                                                   │
│   ├─ OnboardingScreen           (all-files access, adb fallback copy)          │
│   └─ BrowserScreen  ── grid/list, volumes rail, action bar, keyboard handling  │
│        ├─ ImageViewer   ── photo cache, zoom/pan, prev/next, DETAILS           │
│        │     ├─ decodeAny(): Raw | Jpeg | PlatformImage | Packed               │
│        │     └─ AVIF: WebPhoto (WebView <img>, Chromium decoder)               │
│        ├─ VideoPlayer   ── ExoPlayer + hardware decoder, resume, subs          │
│        ├─ TextViewer    ── paged text from NativeBridge.readText               │
│        ├─ SettingsScreen                                                       │
│        └─ ThumbnailStore ── memory LRU → disk cache → produce                  │
│                              routes from MediaFormats                          │
└───────────────────────────────────┬────────────────────────────────────────────┘
                                    │ JNI, JSON strings + packed byte arrays
┌───────────────────────────────────┴────────────────────────────────────────────┐
│ vaultline-ffi   (catch_unwind on every entry, no pointers to Kotlin)            │
├────────────────────────────────────────────────────────────────────────────────┤
│ vaultline-fs    classify · natural_cmp · sort · list_sorted_mode · search      │
│                 read_text · is_text_name · human_bytes                         │
│ vaultline-image decode_scaled · thumbnail · encode_rgb/argb · raw_preview      │
│                 avif_still · orientation_of                                    │
│ vaultline-vfs   VirtualFs trait · OsFs · mount_fs_type                         │
└────────────────────────────────────────────────────────────────────────────────┘
```

Direction of dependency is one way: UI → core helpers → NativeBridge → ffi → fs/image
→ vfs. Never the reverse. Rust never calls back into Kotlin.

---

## 6. The native contract (must not drift)

`dev.vaultline.core.NativeBridge` is the whole boundary. Names are resolved by JNI at
runtime, so renaming the object, the package or a method breaks the app without a
compile error. `proguard-rules.pro` keeps them; do not weaken it.

| Kotlin | Rust symbol suffix | Returns |
|---|---|---|
| `version()` | `version` | crate version string |
| `contractVersion()` | `contractVersion` | `"5"` |
| `probe()` | `probe` | JSON: contract, version, arch, cpus, mem_total_kb, mem_available_kb, page_size |
| `list(path, sortKey, sortDir, detailed)` | `list` | listing JSON (below) |
| `stat(path)` | `stat` | one entry JSON |
| `statMany(paths)` | `statMany` | JSON array of `{path,size,modified,kind,error}` |
| `search(root, query, limit)` | `search` | `{root,query,entries[],truncated}` |
| `volumeFsType(path)` | `volumeFsType` | e.g. `"ntfs"`, `""` when unknown |
| `volumeReadOnly(path)` | `volumeReadOnly` | boolean, from the underlying mount |
| `formatBytes(bytes)` | `formatBytes` | `"1.5 KB"` |
| `classOf(name)` | `classOf` | class id string |
| `decodeImage(path, maxDim)` | `decodeImage` | packed `[w][h][RGBA]` |
| `avifStill(path)` | `avifStill` | packed `[w][h][bitDepth][AV1 OBU]` |
| `rawPreview(path)` | `rawPreview` | packed `[w][h][orientation][JPEG]` |
| `imageOrientation(path)` | `imageOrientation` | 1–8 |
| `thumbnailImage(path, maxDim, quality)` | `thumbnailImage` | packed `[w][h][JPEG]` |
| `encodeJpeg(w, h, pixels, quality)` | `encodeJpeg` | packed `[w][h][JPEG]` |
| `isTextName(name)` | `isTextName` | boolean |
| `looksText(path)` | `looksText` | boolean: the first 8 KB look like text |
| `readText(path, maxBytes)` | `readText` | text JSON or error JSON |
| `mediaInfo(path)` | `mediaInfo` | MediaInfo-style report JSON `{kind, needs_platform, sections[]}` |
| `sniffImage(path)` | `sniffImage` | kind id from the first bytes, or `unknown`/`error` |
| `opsPlanCopy(sources, destDir, shallow)` | `opsPlanCopy` | plan JSON `{items,total_bytes,files,dirs,skipped}` |
| `opsCopyChunk(src, dst, offset, maxBytes, sync)` | `opsCopyChunk` | `{copied,done}` |
| `opsMkdir(path)` | `opsMkdir` | `{ok:true}` or error JSON |
| `opsRename(src, dst)` | `opsRename` | `{ok:true}` or error JSON |
| `opsDeleteBatch(path, budget)` | `opsDeleteBatch` | `{removed,done}` |

Packing rules:

- All integers are **little-endian u32**.
- `decodeImage` failure: `w=0, h=0`, rest is a UTF-8 message.
- `avifStill` / `rawPreview` failure: three zero words, rest is the message.
- `thumbnailImage` / `encodeJpeg` failure: `w=0, h=0`, rest is the message.
- Java `ByteArray` may be returned as `null` only if JNI allocation itself fails.

Listing JSON (`list`):

```json
{ "path": "/storage/...", "contract": 1, "detailed": false, "total": 10000,
  "took_ms": 128,
  "entries": [ { "name": "clip2.mkv", "kind": "file", "size": 0,
                 "modified": null, "class": "video", "meta": false } ] }
```

**The absolute path is deliberately not in each entry.** The shell knows the folder
and joins `name` → `path`. At 10k entries that removes 10k strings from encoding and
parsing. Do not "helpfully" add it back.

Error JSON: `{ "error": "<code>", "message": "<sentence>" }` with codes
`not_found`, `permission_denied`, `not_a_directory`, `io`, `unsupported`, `bad_path`,
`not_text`, `binary`, `panic`, `serialize`, and from contract 2 the file-operation
codes `read_only`, `no_space`, `exists`, `cross_device`, `into_self`, `too_many`,
`too_deep`.

Rules:

1. **No panic crosses the boundary.** Every entry runs inside `catch_unwind` and
   returns an error JSON or a packed error buffer.
2. **No `unsafe` blocks** in the crates. Only the `extern "system"` exports exist, and
   all pointer work goes through the `jni` crate.
3. **Payloads are JSON strings or packed byte arrays**, never Java object graphs.
   One call per operation, not one call per field.
4. Each call is self-contained: no global state, no locks held across calls.
5. Changing any symbol, payload layout or error code means bumping
   `CONTRACT_VERSION` in `crates/vaultline-ffi/src/lib.rs`.

---

## 7. Rust crates

### `vaultline-vfs` (`src/lib.rs`)

The storage abstraction. Today one implementation, `OsFs`, over `std::fs`.

- `Entry { name, path, kind, size, modified_ms }`, `EntryKind {Dir, File, Symlink, Other}`.
- `VirtualFs`: `id`, `label`, `caps`, `list`, `list_names`, `stat`, `read_at`.
- `list_names` uses readdir `d_type` and issues **no stat per entry**; it is what keeps
  10k listings inside budget. It returns `size: 0, modified: None`.
- `VfsError` carries stable codes (`not_found`, `permission_denied`, `not_a_directory`,
  `io`, `unsupported`). Do not change the strings without the contract bump.
- `mount_fs_type(path)` reads `/proc/mounts`, prefers a volume-id match and reports
  the underlying filesystem (e.g. `ntfs`) rather than the FUSE shim.
- Tier 2 USB (raw UMS, FAT/exFAT/NTFS) will implement the same trait. Nothing above
  this crate may assume `std::fs` semantics.

### `vaultline-fs` (`src/lib.rs`)

Directory semantics, backend-agnostic and allocation-frugal.

- `classify(&Entry) -> MediaClass` from the extension table: folder, image, video,
  audio, document, archive, apk, font, other. One table, used by grid, list and viewer.
- `natural_cmp` — allocation-free, case-insensitive, digit-run aware
  (`clip2` before `clip10`). ASCII fast path; Unicode path falls back to char folding.
  This comparator is why 10k sorting went 392 ms → 128 ms. Keep it allocation-free.
- `sort(entries, SortKey, SortDir)` — **folders always lead**, even in DESC. Ties fall
  back to natural name order so listings never reshuffle.
- `list_sorted_mode(fs, dir, key, dir, ListMode)` — the only listing entry point.
- `search(fs, root, query, limit)` — depth-first, MAX_DEPTH 24, stops at `limit`.
- `read_text(path, max_bytes)` → `TextPreview { text, bytes, truncated, encoding, lines }`.
  Detects UTF-8 BOM, UTF-16 LE/BE; rejects binaries with `InvalidData`; never cuts
  mid-line. `TEXT_MAX_BYTES` = 512 KB.
- `is_text_name` + `TEXT_EXT` — the single source of truth for the text viewer.
- `human_bytes` — formatting lives here so Kotlin and Rust cannot disagree.

### `vaultline-image` (`src/lib.rs`)

Decoding under the RAM budget.

- `decode_scaled(path, max_dim)` picks the path: RAW → embedded preview; HEIC/AVIF/JXL/
  JP2/SVG → typed `Unsupported`; JPEG magic `FF D8 FF` → scaled JPEG; else whole decode.
- **JPEG decodes at a reduced DCT scale** (`jpeg_decoder::Decoder::scale`), so a 20 MP
  photo is never materialised full size. No megapixel cap for JPEG. EXIF orientation
  is applied. CMYK, L8 and L16 are converted.
- **Non-JPEG formats decode whole** and are capped at `MAX_MEGAPIXELS_WHOLE_DECODE = 24`
  with `TooLarge { megapixels, limit }`.
- **RAW** (`RAW_EXT`) is shown from its largest embedded JPEG preview: scan for
  `FF D8 FF`, probe headers, keep the biggest ≥ 1.6 MP; bytes end at the first `FF D9`.
  `raw_preview` returns those JPEG bytes for the platform decoder (faster on this SoC).
  No demosaic — it cannot fit in this TV's RAM.
- **AVIF**: `avif_still` parses the ISO-BMFF container with `avif_parse` and returns
  width, height, bit depth and the AV1 OBU. Decoding is the TV's `video/av01` decoder.
  No pure-Rust AV1 builds for 32-bit ARM.
- `thumbnail(path, max_dim, quality)` = decode → scale → JPEG encode in one call.
  `encode_rgb` / `encode_argb` are the same encoder for pixels produced elsewhere
  (video frames). Thumbnails are ≤ 4 MB, quality clamped 40–95, transparent pixels
  composited on `#0C0D0F` (the app background).
- `orientation_of(path)` reads EXIF without decoding pixels.
- Every failure is a typed `ImageError` with a sentence a person can read.

### `vaultline-ffi` (`src/lib.rs`)

Thin, strict, panic-contained. See §6 for the table. Notable details:

- `guard(...)` wraps string-returning entries; byte entries use `catch_unwind` directly.
- `statMany` is batched metadata for the visible window: one call, up to 256 paths,
  instead of 60 round trips.
- `search` clamps `limit` to 1..5000.
- `readText` caps `max_bytes` at `TEXT_MAX_BYTES` and refuses non-text names first.
- `probe` reports memory and page size for diagnostics.

### `vaultline-bench` (`src/main.rs`)

On-device benchmark of the same listing code the app uses. Usage:
`vaultline-bench <dir> [runs]`. It prints per-run and median names-only and
names+metadata timings. Build with `cargo ndk`, push to `/data/local/tmp`.

---

## 8. Kotlin modules

### Entry and lifecycle

`MainActivity` creates `StorageRepository`, initialises `ThumbnailStore` and
`HiddenWebAvif`, reads `SettingsStore`, and shows `OnboardingScreen` until
`hasAllFiles()` is true, then `BrowserScreen`. Deep-link extras are read in
`onCreate`. Because the activity is `singleTask`, `onNewIntent` calls `recreate()`
so a second intent is actually applied. `onTrimMemory` releases the headless AVIF
WebView.

### `data/`

| File | Responsibility |
|---|---|
| `Model.kt` | `ViewMode`, `SortKey` (with wire strings `name/size/modified/kind`), `FileRow`, `StatInfo`, `VolumeInfo` (with `typeLabel`) |
| `Settings.kt` | Immutable `Settings` (9 fields) + `SettingsStore` over SharedPreferences `vaultline-settings`, exposed as a Compose `mutableStateOf` with `set {}` and `reset()` |
| `StorageRepository.kt` | Volume list from `StorageManager`, real paths, `StatFs` totals, writability by `Os.access(W_OK)`, `hasAllFiles()`, `openAllFilesSettings()` |

Rules: settings are one record read by browser, viewer and player — never copy a
value into a second source of truth. Volume write-ability comes from the kernel, not
`File.canWrite()`.

### `core/`

| File | Responsibility |
|---|---|
| `MediaFormats.kt` | The **only** routing table: preview route (`Rust`, `Jpeg`, `PlatformImage`, `Video`, `Avif`, or null) and viewer route (`Avif`, `PlatformImage`, `Raw`, `Jpeg`, `Packed`); the 8 MP platform-JPEG switch; header-only `boundsOf` |
| `ThumbnailStore.kt` | 3-layer cache: 10 MB bitmap LRU → disk JPEGs under `cacheDir/thumbs` (192 MB cap) → produce. Two workers (`Semaphore(2)`), in-flight dedupe, `.none` markers for files with no preview, interactive gate while a viewer is open, warm-ahead `prefetch`, `lastMs`/`lastSource` for QA |
| `AvifStill.kt` | AVIF grid previews under the AV1 decoder's 1920×1088 limit: `MediaCodec` `video/av01` + `Yuv420` → `Bitmap` |
| `HiddenWebAvif.kt` | Headless WebView fallback for AVIF previews above that limit; serves one file through `shouldInterceptRequest`, returns a bitmap, releases the renderer when idle |
| `WebPhoto.kt` | Full-screen AVIF: a WebView page whose single `<img>` is Chromium's decoder; bytes never enter JavaScript; CSS transform does zoom/pan; returns loaded size/timing to Compose |
| `VideoFrame.kt` | First-frame extraction when the platform retriever returns nothing (MPG, MXF), via `MediaExtractor` + decoder |
| `Yuv420.kt` | YUV420 → ARGB bitmap conversion for platform frames |
| `ImageBench.kt`, `ThumbBench.kt` | QA timing harnesses started by intent extras |

### `ui/`

| File | Responsibility |
|---|---|
| `BrowserScreen.kt` | The main screen: volume rail, grid/list, breadcrumb, details sheet, error state, status strip, key handling, navigation into all viewers |
| `ImageViewer.kt` | Full-screen photo: 12 MB bitmap LRU, `decodeAny` routes, zoom/pan, prev/next, DETAILS panel, AVIF via `WebPhoto` |
| `VideoPlayer.kt` | Media3 `ExoPlayer` + `PlayerView`, renderer fallback, resume position, ±10 s, INFO, codec-specific error text |
| `TextViewer.kt` | Paged text, wraps long lines, ACTION bar (INFO/CLOSE), info panel, binary refusal |
| `PdfViewer.kt` | Platform `PdfRenderer` pages: whole-page / fit-width, page keys, ACTION bar (INFO/CLOSE), info panel |
| `SettingsScreen.kt` | Rows for every setting, applies immediately, cache size and clear |
| `ActionBar.kt` | `BarItem` + `ActionBar` composable: the MENU replacement |
| `Components.kt` | `Hairline`, `MicroLabel`, `FocusFrame`, `CapacityBar`, `VolumeRow`, `FactColumn`, `RightAligned` |
| `Glyphs.kt` | Vector class glyphs drawn with Canvas (no icon font) |
| `Thumbs.kt` | `FileThumb` (glyph or preview, badge) used by grid and list |
| `VaultDesign.kt` | `Vault` colour tokens and `VaultType` text styles |
| `Onboarding.kt` | All-files access screen with the adb fallback text |

---

## 9. Flows you will touch most

### 9.1 Opening a folder

1. `BrowserScreen` calls `NativeBridge.list(path, sortKey, sortDir, detailed=false)`
   on `Dispatchers.IO`.
2. Rust lists names only (`list_names`, no per-entry stat), classifies and sorts
   (folders first), and returns JSON with `meta=false`.
3. Kotlin builds `FileRow`s by joining `name` with the folder path, shows them, and
   then asks `statMany` for the visible window and merges `StatInfo` into `rows`.
4. If the folder grew or the user changed sort, the whole call repeats; there is no
   incremental protocol yet.

### 9.2 A grid/list preview

`FileThumb` → `ThumbnailStore.load(path, cls, width, quality)`:

1. memory LRU hit → return bitmap;
2. disk hit (`<sha>` JPEG or `<sha>.none` marker) → decode or return null;
3. `MediaFormats.thumbnailRoute` decides:
   - `Rust` → `NativeBridge.thumbnailImage`, JPEG bytes straight to cache;
   - `Jpeg`/`PlatformImage` → `BitmapFactory` (+ orientation) → `NativeBridge.encodeJpeg`;
   - `Video` → `MediaMetadataRetriever`; if no frame, `VideoFrame` (MPG/MXF) →
     `encodeJpeg`;
   - `Avif` → `AvifStill`, or `HiddenWebAvif` above the size limit → `encodeJpeg`;
   - `null` → write a `.none` marker, draw the glyph.
4. Failures are remembered, so a bad file costs 1–2 ms next time and after restart.

### 9.3 An image in the viewer

`MediaFormats.decodeRoute`:

- `Avif` → `WebPhoto.show(path)`; the page's `<img>` decodes; zoom/pan are a CSS
  transform; no bitmap is created.
- `PlatformImage` (HEIC/HEIF) → `BitmapFactory` with `inSampleSize`.
- `Raw` → `NativeBridge.rawPreview` → `BitmapFactory` → apply orientation.
- `Jpeg` → bounds first; if ≥ 8 MP and `platformJpeg` setting is on, decode on the
  platform with DCT sampling and apply `imageOrientation`; otherwise
  `NativeBridge.decodeImage` (Rust).
- `Packed` → `NativeBridge.decodeImage` (Rust) for PNG/GIF/WebP/BMP/TIFF.

Failures become a readable message with the reason, and the file's real name.

### 9.4 Video

`VideoPlayer` builds a `MediaItem` from the real path, uses `ExoPlayer` with
`DefaultRenderersFactory` fallback, resumes from the `vaultline-playback` prefs, seeks
±10 s, loads sidecar subtitles, and maps `PlaybackException` to a specific sentence
(e.g. "High 10, this TV's decoder is 8-bit only"). `ThumbnailStore.enterInteractive()`
is held while playing so grid previews do not compete for CPU.

### 9.5 Text

`NativeBridge.isTextName(name)` gates the viewer. `readText` returns the first
≤ 512 KB with detected encoding, `TextViewer` wraps and pages it. `binary` and
`not_text` errors are shown as sentences, never as mojibake.

### 9.6 Input and focus

There is no MENU dependency. Focus lives in one of three zones: `Rail`, `Content`,
`Bar`. LEFT from content reaches the rail, DOWN reaches the action bar, RIGHT/OK act
on bar items. The bar has two pages: browse (UP, SORT, ORDER, LAYOUT, RESCAN,
SETTINGS, FILES) and file operations, reached with OK on FILES (BACK, SELECT, ALL,
COPY, CUT, PASTE, DELETE). A USB keyboard adds Ctrl+C/X/V/A, Space/Insert and
Delete; they drive the same functions as the bar, so both stay in one place. Viewers each have their own bar (ZOOM/DETAILS/PREV/NEXT/CLOSE, and
PLAY/−10s/+10s/INFO/CLOSE). BACK closes the viewer, then leaves the folder, then asks
to exit. Keep every new action reachable this way.

---

## 10. Format routing table (source of truth: `MediaFormats.kt`)

| Format | Grid/list preview | Full-screen viewer |
|---|---|---|
| JPEG | `Jpeg` (platform, then Rust encode) | Rust scaled decode; platform above 8 MP |
| PNG, GIF, WebP, BMP | `Rust` under 8 MP; platform `ImageDecoder` (sampled) from 8 MP up | same rule, no 24 MP refusal |
| TIFF, TGA, PNM, QOI, DDS, farbfeld | `Rust` | Rust (24 MP cap) |
| HDR, EXR | glyph | Rust (24 MP cap) |
| HEIC/HEIF | `PlatformImage` (289 ms) | platform `BitmapFactory` |
| AVIF | `Avif` (AV1 decoder < 1920×1088, else hidden WebView) | `WebPhoto` (Chromium `<img>`) |
| Camera RAW (CR2, NEF, ARW, DNG, …) | `Rust` (embedded JPEG) | embedded JPEG via platform decoder |
| MP4/M4V/MOV/MKV/WebM/TS/FLV/3GP | `Video` | Media3 hardware decode |
| MPG/MPEG/MXF | `Video` (first frame from track) | Media3 |
| AVI/WMV | glyph (extractor reports `video/x-unknown`) | Media3 (AVI plays, WMV is refused with a reason) |
| Audio | glyph | Media3 |
| Text | glyph | `TextViewer` |
| JPEG XL | glyph (viewer-only) | Rust `jxl-oxide`, 8 MP cap, typed message above it |
| JPEG 2000 | `Rust`, decoded at reduced size | Rust `jpeg2k`, no MP cap |
| SVG/SVGZ | hidden WebView | `WebPhoto` page (same path as AVIF) |

A decode that fails by extension is retried once on the first bytes
(`NativeBridge.sniffImage`), so a PNG named `.jpg` or a file with no extension
still opens. The normal path pays nothing for it.

When a new format is added, change `MediaFormats` **and** the Rust extension tables,
then the README table. Never branch on extensions inside a UI file.

Documents do not go through `MediaFormats` routing for their content: DOCX, XLSX,
PPTX, ODT/ODS/ODP, EPUB, RTF, HTML and legacy DOC/XLS/PPT are converted to text in
`crates/vaultline-fs/src/textview.rs` + `docs/` and arrive as a normal `readText`
payload (tables carry `table` in the encoding label so the viewer can pan). PDF is
the one exception: `.pdf` opens `ui/PdfViewer.kt` on the platform `PdfRenderer`,
wired from `BrowserScreen.open`. A file whose name says nothing is sniffed with
`NativeBridge.looksText` (one 8 KB read) before it falls back to DETAILS.

The **INFO** key (`I` on a keyboard) opens `ui/FileInfoPanel.kt` on any file, in the
browser and in every viewer. It shows the report from `NativeBridge.mediaInfo`
(`crates/vaultline-info` → `core/MediaInfo.kt`, which adds a "Playback on this TV"
section from `MediaCodecList` for audio/video). The panel is full-screen, D-pad
scrolled (↑/↓, CH+/CH-, OK/BACK/INFO closes), loads off the main thread, and is also
what the browser's DETAILS overlay now shows. Every viewer has a clickable **INFO**
button on its on-screen action bar (pointer tap works, and MENU opens the bar);
`TextViewer` and `PdfViewer` reach the bar by pressing DOWN on the last page.

---

## 11. Invariants and conventions

1. **Folders first** in every sort, both directions.
2. **One routing table** (`MediaFormats`). No per-screen extension checks.
3. **No panic across JNI.** New entry points use `guard`/`catch_unwind`.
4. **Bounded everything:** list sizes, search depth, text bytes, decode megapixels,
   thumbnail workers, cache bytes. New code needs the same ceilings.
5. **No path strings in listing entries.** Join in Kotlin.
6. **Rust owns text and numbers** that must agree across layers (`human_bytes`,
   `is_text_name`, class ids). Do not duplicate those tables in Kotlin.
7. **Main thread is for UI only.** Listing, decoding, encoding and disk go to
   `Dispatchers.IO` or a bounded worker.
8. **Errors are typed and readable.** No `e.toString()` shown to the user.
9. **Compose state, not listeners**: settings and UI state are `mutableStateOf`.
10. **No new dependency** without a reason tied to the TV's limits. The app has
    Compose, Media3, `jni`, `serde`, `image`, `jpeg-decoder`, `avif-parse` only.
11. **No `unsafe`** in the Rust crates; JNI exports are `extern "system"` only.
12. **Comments explain why**, with the measurement that drove the choice.
13. Kotlin style: 4-space indent, `object` for stateless stores, explicit imports,
    `runCatching` around platform calls that can throw on this TV.
14. Naming: Rust crates `vaultline-*`; Kotlin packages `dev.vaultline.tv.*`;
    prefer the project's words (listing, preview, viewer, rail, action bar, glyph).

---

## 12. Current state, budgets and gaps

Verified working: browsing internal + NTFS USB, grid/list, sorting, previews for
every table format above, 96 MP JPEG at 1280 px, RAW previews, AVIF previews and
viewing, HEIC through the platform, text preview, hardware video with resume and
subtitles, settings persistence, D-pad-only operation.

Measured: 10k-entry listing 128 ms native / 252–340 ms end-to-end (over the 200 ms
budget, top roadmap item); 96 MP JPEG 0.8 s; AVIF 24 MP 1.08 s; idle PSS 55.5 MB,
87 MB with a 100 MP photo; APK 9.5 MB with three ABIs.

Built since this section was written: copy/cut/paste/delete with a progress
overlay and BACK to cancel (bounded Rust steps in `crates/vaultline-fs/src/ops.rs`),
USB hotplug with a storage-service watcher and a rail that names unmounted or
unreadable drives, and the JXL/JP2/SVG routes in the table above.

Not built (do not assume): search UI (native `search` exists, unused), indexer,
Tier 2 USB (exFAT, NTFS write), HDR tone mapping, track picker, subtitle delay,
TalkBack labels, baseline profile, 1-hour soak. Full list in `STATUS.md`, and the
defects found while landing the feature pack are in `ISSUES-FOR-CLAUDE.md`.

Next in order: (1) cut the 10k end-to-end cost under 200 ms with a compact payload;
(2) search UI over the existing native search; (3) media probing into
`MEDIA_MATRIX.md`; (4) Tier 2 USB read path with exFAT first; (5) file operations
with progress, cancel and resume; (6) polish.

---

## 13. How to work in this repository

When asked for a feature:

1. Read this file, then the files named for that area. Do not guess an API that this
   file documents — check the source in this archive.
2. Decide the layer first: listing/sorting/classification/text/image work belongs in
   Rust; anything needing Android APIs (Media3, MediaCodec, WebView, StorageManager,
   permissions) belongs in Kotlin.
3. Keep the flow one way. New JNI calls need a `NativeBridge` declaration, a matching
   `Java_dev_vaultline_core_NativeBridge_*` export, and a contract version bump if the
   payload changes.
4. Put a new feature's code in its own file when it is a component (a screen, a
   renderer, a codec path, a store). Small additions go into the file that already
   owns that responsibility. Do not create parallel copies of `MediaFormats`,
   sorting, classification or the settings record.
5. Match the design tokens (`Vault`, `VaultType`) and the D-pad focus model. Every new
   control must be reachable with arrows and OK, and must not require MENU.
6. Verify with the smallest check that covers the change: `cargo test --workspace`
   for Rust logic, `./gradlew :app:assembleDebug` (or `assembleRelease`) for Kotlin.
   State clearly what you could not check on the TV.
7. Update this file and `STATUS.md` when behaviour, routes or limits change.

Deliver new feature code as separate, complete files, with the package/import lines
and the exact place each one is called from. Say which existing file gains the call
site and show that edit.

---

## 14. Glossary

- **Listing** — one directory read, sorted, returned as JSON.
- **Preview / thumbnail** — small JPEG for a grid or list cell, cached in memory and on disk.
- **Viewer** — full-screen screen for one file (image, video, text).
- **Route** — the decision in `MediaFormats` about who decodes a file.
- **Glyph** — vector class icon drawn when no preview exists.
- **Rail** — the left column of volumes.
- **Action bar** — the on-screen button row that replaces the MENU key.
- **Zone** — `Rail`, `Content` or `Bar`; which area currently has focus.
- **Tier 1 / Tier 2** — OS-mounted volumes vs userspace USB drivers (Tier 2 not built).
- **Packed buffer** — little-endian header words followed by payload bytes across JNI.
- **`meta`** — whether size/mtime are loaded for an entry yet.
