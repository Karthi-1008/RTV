<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/vaultline-banner-dark.svg">
  <img alt="Vaultline banner" src="assets/readme/vaultline-banner-dark.svg" width="100%">
</picture>

<br>

[![Platform](https://img.shields.io/badge/platform-Android%20TV-3DDC84?style=for-the-badge&logo=android&logoColor=white)](#)
[![Core](https://img.shields.io/badge/core-Rust-orange?style=for-the-badge&logo=rust&logoColor=white)](#)
[![Shell](https://img.shields.io/badge/ui-Kotlin-7F52FF?style=for-the-badge&logo=kotlin&logoColor=white)](#)
[![Remote First](https://img.shields.io/badge/control-D--pad%20first-00D4FF?style=for-the-badge)](#)
[![Device Tested](https://img.shields.io/badge/tested-TCL%20C06-111827?style=for-the-badge)](#)

<h3>A fast, remote-first file manager for Android TV.</h3>

<p>
Browse huge folders, open photos, preview text, play videos, and inspect real storage paths from a TV remote, with a Rust core built for low-memory hardware.
</p>

</div>

---

## ✨ Why Vaultline exists

Most TV file managers assume touch, mouse, fast CPUs, or a modern phone-class Android stack.

**Vaultline does not.**

It is built around a real Android TV: **TCL C06, MStar MT5867, Android 11, 720p, 1 GB RAM, 32-bit userspace**. Every major claim in this repository is measured on that physical device, not guessed from an emulator.

> Fast where the TV can be fast. Honest where the TV has a hardware limit.

---

## 🎬 Preview

<p align="center">
  <img src="assets/readme/interface-preview.svg" alt="Vaultline interface preview" width="92%">
</p>

<p align="center">
  <sub>Stylized illustration of the layout, not a device screenshot. Real TV screenshots are in <code>recon/shots/</code>.</sub>
</p>

---

## ⚡ Highlights

<table>
<tr>
<td width="50%">

### 🕹️ Remote-first navigation
- D-pad focused from the first screen
- Custom TV focus ring
- On-screen action bar
- No dependency on the remote MENU key
- Works with arrows, OK, BACK

</td>
<td width="50%">

### 🧠 Rust-powered core
- Fast native directory listing
- Natural sorting
- Real file metadata
- JNI bridge into Kotlin UI
- Designed for 1 GB RAM hardware

</td>
</tr>
<tr>
<td width="50%">

### 🖼️ Serious media handling
- Photo thumbnails
- Video thumbnails
- RAW embedded previews
- AVIF viewer through WebView `<img>`
- Large JPEG fast path

</td>
<td width="50%">

### 📺 TV-honest playback
- Media3 hardware playback
- Resume position
- 10-second seek
- Sidecar subtitles
- Clear codec failure messages

</td>
</tr>
</table>

---

## 🧩 Architecture

<p align="center">
  <img src="assets/readme/architecture.svg" alt="Vaultline architecture" width="90%">
</p>

Vaultline keeps the heavy work close to the metal:

| Layer | Role |
|---|---|
| **Kotlin shell** | Android TV UI, D-pad focus, settings, viewer/player screens |
| **Rust core** | File listing, metadata, sorting, image/thumbnail helpers |
| **Media3** | Video/audio playback through the TV hardware decoder |
| **WebView path** | AVIF full-screen rendering through Chromium’s own decoder |
| **Cache layer** | Memory LRU + disk thumbnails + no-preview markers |

---

## 🚀 What works today

<p align="center">
  <img src="assets/readme/feature-map.svg" alt="Vaultline feature map" width="92%">
</p>

### File browsing

- Browse internal storage and OS-mounted USB volumes through real paths
- Grid and dense list layouts
- Natural sorting: `clip2` appears before `clip10`
- Sort by name, size, date, and type
- Real metadata: size, date, filesystem type, free space, read-only state
- Batched metadata loading for visible rows
- 10,000-entry directory support with measured native timings

### TV controls

- Full D-pad navigation
- Custom focus ring
- On-screen action bar:
  - `UP`
  - `SORT`
  - `ORDER`
  - `LAYOUT`
  - `RESCAN`
  - `SETTINGS`
- Works even on remotes that never send `KEYCODE_MENU`

### Settings

- Layout
- Sort
- Order
- Thumbnails on/off
- Photo detail size
- Fast JPEG path
- Thumbnail quality
- Video resume
- Timing strip
- Thumbnail cache size
- Clear cache
- Reset

---

## 🖼️ Image support

| Format | Status | Notes |
|---|---:|---|
| JPEG | ✅ | Scaled decode, fast platform path for large images |
| PNG | ✅ | Whole decode up to 24 MP |
| GIF | ✅ | First frame |
| WebP | ✅ | Static and animated first frame |
| BMP | ✅ | Supported |
| TIFF | ✅ | Supported sub-formats, up to 24 MP |
| HEIC / HEIF | ✅ | Platform decoder |
| AVIF | ✅ | Viewer uses Chromium/WebView image decoder |
| RAW | ✅ | Uses embedded camera JPEG preview |
| ICO / TGA / PNM | ✅ | Supported |
| JPEG XL / JP2 / SVG | ❌ | Not implemented |

---

## 🎞️ Video and audio support

<p align="center">
  <img src="assets/readme/media-matrix.svg" alt="Vaultline media matrix" width="92%">
</p>

| Media | Result on tested TV |
|---|---|
| H.264 8-bit 4:2:0 up to 1080p60 | ✅ Plays |
| HEVC Main / Main10 up to 1080p | ✅ Plays |
| VP9 up to 1080p | ✅ Plays |
| AV1 up to 720p | ✅ Plays |
| MPEG-2 TS | ✅ Plays |
| MPEG-4 ASP AVI | ✅ Plays |
| H.264 High 10 | ❌ Hardware decoder rejects |
| H.264 High 4:2:2 | ❌ Hardware decoder rejects |
| 4K video | ❌ Decoder/panel cap |
| DTS / TrueHD / Atmos | ⚠️ Video plays, audio silent |

For unsupported files, Vaultline shows a readable explanation instead of exposing a raw decoder dump.

---

## 🧪 Measured performance

| Case | Result |
|---|---:|
| Native listing, 10,000 entries | **128 ms** |
| Internal root listing | **2.2 ms median** |
| NTFS root listing | **3.0 ms median** |
| 96 MP JPEG viewer open | **~1.1 s** |
| 24 MP AVIF through WebView viewer | **~1.1 s cold, 175 ms warm** |
| Warm thumbnail revisit | **1 to 2 ms** |
| App cold first frame | **~0.99 s** |
| Idle browsing memory | **~55 MB PSS** (69 MB after a 10,000-file browse) |

---

## 🧊 Thumbnail pipeline

```mermaid
flowchart LR
    A[Folder opens] --> B[Visible cells]
    B --> C{Preview allowed?}
    C -->|Yes| D[Decode thumbnail]
    C -->|No| E[Class glyph]
    D --> F[Memory LRU]
    D --> G[Disk cache]
    F --> H[1-2 ms warm revisit]
    G --> H
    E --> I[No-preview marker]
    I --> J[Skip future slow work]
```

Preview policy is intentionally conservative. If a format is slow or impossible on the tested TV, Vaultline uses a glyph and remembers that decision.

---

## 🧠 AVIF design

AVIF is handled differently depending on where it appears.

| Location | Decoder path | Why |
|---|---|---|
| Full-screen viewer | WebView `<img>` | Fastest measured path, no 1920×1088 AV1 decoder ceiling |
| Grid/list preview | AV1 decoder or hidden WebView | Preview must become a cached bitmap |
| Other image formats | Rust/platform route | Keeps existing image pipeline simple |

The viewer does not decode AVIF in JavaScript. The file is streamed to Chromium as `image/avif`, and the WebView paints it directly.

---

## 🧰 Convert unsupported video for TV

Vaultline includes a helper script for files the TV hardware cannot decode.

```bash
tools/convert-for-tv.sh movie.mkv
tools/convert-for-tv.sh movie.mkv out.mp4
HW=1 tools/convert-for-tv.sh clip.mxf
PRESET=fast CRF=21 tools/convert-for-tv.sh long_file.mkv
```

The output targets the safe intersection for the tested TV:

- H.264 High
- 8-bit
- 4:2:0
- Maximum 1920×1080
- AAC stereo

---

## 📁 Repository map

```
.
├── android/app/            Kotlin shell: Activity, storage, Media3, Compose UI
├── crates/                 Rust workspace: vfs, fs, image, ffi, bench
├── docs/                   Compatibility, media matrix, device report, ADRs
├── recon/                  Device dumps, logs and TV screenshots
├── tools/                  build.sh, run.sh, convert-for-tv.sh, matrix.sh
├── STATUS.md               Current verified state and gaps
└── README.md               Project overview
```

---

## 🔐 Permissions

Vaultline uses Android’s all-files-access flow because a TV file manager needs to browse real folders and external storage paths.

For TVs whose Settings app does not expose the permission screen, the repository documents an ADB fallback path.

---

## 🧭 Current status

| Area | State |
|---|---|
| Browse | Partial, core browsing works |
| Images | Partial, broad viewer and thumbnail support |
| Video | Partial, hardware playback and measured compatibility |
| Text preview | Working |
| Settings | Working |
| File operations | Not started |
| Raw USB userspace drivers | Not started |
| Search UI | Not started |
| Accessibility polish | Not finished |

See [`STATUS.md`](STATUS.md) for the full verified list and the explicit gaps.

---

## 🛣️ Roadmap

1. Reduce 10k end-to-end listing wall time below 200 ms
2. Add search UI over the existing native search entry point
3. Add index-backed search
4. Build Tier 2 USB read path, starting with exFAT
5. Add copy, move, delete, progress, cancel, resume
6. Improve TalkBack, high-contrast mode, and long-run stability checks

---

## 📚 Deep docs

| Document | What it covers |
|---|---|
| [`STATUS.md`](STATUS.md) | Verified features, measurements, gaps, next work |
| [`docs/COMPATIBILITY.md`](docs/COMPATIBILITY.md) | What the TV can and cannot decode |
| [`docs/MEDIA_MATRIX.md`](docs/MEDIA_MATRIX.md) | 41-file media matrix measured on device |

---

## 🤝 Contributing

Contributions are welcome, but this project is measurement-driven.

Good contributions include:

- Real-device logs
- Reproducible media samples
- Clear before/after timings
- Small focused changes
- Respect for low-RAM Android TV hardware

Please avoid changes that assume:

- Touch input
- Mouse input
- 64-bit only devices
- Modern Android-only APIs
- Unlimited memory
- Software video decoding on weak ARMv7 CPUs

---

## 🧑‍💻 Author

Built and tested by **Karthi** on real Android TV hardware.

If this project helps you, star the repo and share the device you tested it on.

---

<div align="center">

<img src="assets/readme/footer-wave.svg" alt="Vaultline footer" width="100%">

<br>

<strong>Vaultline</strong><br>
Fast file browsing for the TV you actually own.

</div>
