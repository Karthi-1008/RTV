# STATUS — Vaultline

Updated 2026-12-06. Target device: TCL C06, MStar MT5867, Android 11, 720p, 1 GB RAM,
**armeabi-v7a only** (see `docs/DEVICE_REPORT.md`).

## Verified on the physical TV

| Capability | Evidence |
|---|---|
| Signed release APK installs and launches from LEANBACK_LAUNCHER | `recon/shots/v2_browse.png` |
| Rust core reached over JNI (version + JSON listing) | status strip shows native `core` timing; `v1.png` |
| Browse internal storage and the NTFS stick through real paths | `v1.png`, `v7_usb.png` |
| D-pad: focus move, open folder, BACK, MENU overlay | `v2_browse.png` → `v2_entered.png` → `v2_actions.png` |
| Grid and dense list modes, sort by name/size/date/type | `v3_list.png` (natural order `clip2` before `clip10`) |
| Unicode names render (Tamil, Arabic, emoji) and truncate cleanly | `v3_list.png` |
| Batched metadata for the visible window | sizes appear in grid, `v5_10k_warm.png` |
| Image viewer with Rust decode, OK=2× zoom, D-pad pan, next/prev | `v6_image.png`, `v6_image_zoom.png` |
| 20 MP camera JPEG opens (scaled JPEG decode, EXIF orientation) | `recon/shots/v11_20mp.png`, decode log 1280×853 in 869 ms |
| Unsupported codec gets a specific message, not a raw Media3 dump | 10-bit H.264 → “High 10, decoder is 8-bit only” (`v10_tenbit.png`) |
| Text preview: UTF-8, UTF-16, 126-page log, binary refusal | `v15_text_md.png`, `v15_utf16.png`, `v15_biglog_p2.png`, `v15_binary.png` |
| HEIC opens through the platform decoder when Rust has none | 1440×960 in 621 ms, `v16_heic.jpg` |
| 10-bit HEVC and 40 Mbps H.264 play | `v16_hevc10.jpg`, `v16_40mbps.jpg` |
| 41-file codec/profile/bitrate matrix measured on device | `docs/MEDIA_MATRIX.md`, raw `recon/matrix.txt` |
| AVIF opens through the TV's AV1 decoder | 656×369 in 773–855 ms (`recon/shots/avifx.png`) |
| Camera RAW opens from its embedded preview | CR2 4000×3000 preview → 960×1280 in 376 ms; NEF 567 ms; RAW without preview fails in 32 ms with a typed message |
| Big JPEG decode 3× faster | 96 MP 2528 → **817 ms**, 12 MP 1958 → **1057 ms** (`--es benchimg` comparison) |
| Converted 10-bit H.264 and 4K files play | `tools/convert-for-tv.sh` → `avc1.640029` 1080p, `play ready` on both |
| Video playback: 7.4 GB MKV from NTFS, hardware decode, chrome auto-hide | `v7_playing.png` |
| All-files permission onboarding with adb fallback copy | code path + `appops` grant verified |

## Measured on the TV (bench binary + app timings)

`vaultline-bench` runs the same `core-fs` code as the app, on-device:

| Case | Mode | Median |
|---|---|---|
| Internal root, 13 entries | names | 2.2 ms |
| 2,000 entries | names | 68.6 ms |
| 2,000 entries | names + metadata | 97.1 ms |
| **10,000 entries** | **names** | **128.0 ms** |
| 10,000 entries | names + metadata | 271.4 ms |
| NTFS root, 5 entries | names | 3.0 ms |
| NTFS root, 5 entries | names + metadata | 6.5 ms |
| Raw `readdir` of 10k (OS floor) | — | 88.5 ms |

Budget check, §5 (“10,000-entry directory listing visible < 200 ms”):

- Native listing: **PASS** at 128 ms names-only in the bench.
- End-to-end on the current build (logcat, `core` + `wall` per listing): 10,000
  entries at **182–233 ms native / 252–340 ms wall**. The wall number is over the
  200 ms budget, so the end-to-end budget currently **fails** even though the
  native path passes. The remaining cost is JSON payload construction (10k names)
  and Compose state assignment, not disk.
- The 300 ms that made 10k slow was **our comparator**, not the disk: an
  allocation-free byte-wise natural sort replaced a per-comparison lowercase and
  took 10k from 392 ms to 128 ms.

Other measured facts:

| Metric | Value |
|---|---|
| Internal write, `dd` 64 MB | 106 MB/s |
| `ls -l` internal (FUSE) | ~51 ms for 11 entries |
| App cold first frame | ~0.99 s (`Davey!` in logcat) |
| 20 MP JPEG (5472×3648) → 1280×853 | 869 ms and 895 ms on two opens |
| 4-item folder listing | core 0–5 ms, wall 53–60 ms |
| App PSS after browsing 10k | ~69 MB total, Java heap 16.8 MB |
| APK size, armeabi-v7a only | 7.1 MB (was 4.9 MB before the JPEG decoder and EXIF support) |
| APK size, three ABIs | see `tools/build.sh` output |

## Phase state

| Phase | State |
|---|---|
| P0 Recon + hello-world on TV | **Done** |
| P1 Foundations (workspace, FFI, build, design tokens) | **Done**, ADR-001 spike still open |
| P2 Browse (internal + OS-mounted USB, sort, views, focus, text preview) | **Partial** — browsing and text preview work; search UI, watchers and index not built |
| P3 Images | **Partial** — viewer + decode: any-resolution JPEG (scaled, platform fast path ≥ 8 MP), EXIF orientation, PNG/GIF/WebP/BMP/ICO/TGA/PNM/DDS/HDR/EXR/QOI up to 24 MP whole-decode, HEIC through the platform decoder, AVIF through the platform AV1 decoder, RAW through its embedded preview; no thumbnails, no cache, no JXL/JP2/SVG |
| P4 Video | **Partial** — Media3 hardware playback with decoder fallback, resume, seek, sidecar subtitles, codec-specific failure messages, 41-file measured matrix; HEVC Main10/AV1/VP9/MPEG-2/AVI verified; H.264 10-bit and 4:2:2 are hardware gaps; no HDR verification |
| P5 Raw USB (Tier 2) | **Not started** — NTFS is read through the kernel's read-only mount |
| P6 File operations | **Not started** |
| P7 Polish | **Not started** |

## Explicit gaps (do not assume these work)

- Thumbnails, blurhash placeholders, on-disk thumbnail cache, video keyframe thumbs.
- JPEG XL, JPEG 2000, SVG. HEIC works through the Android platform decoder,
  and AVIF through the platform AV1 decoder, not Rust.
- RAW is shown from its embedded camera JPEG (what the camera LCD shows). Full
  demosaic, highlight recovery and colour matrices would need a `rawler`-class
  pipeline and far more RAM than this device has.
- HDR10/HLG signalling and tone mapping; Dolby Vision and HDR10+ are absent on
  this panel (HWC reports `dv=false`, `hdr10plus=false`).
- DTS/TrueHD/Atmos: no decoder on this TV. Measured: the video track still plays
  and the audio track is skipped (silent), rather than failing the whole file.
- H.264 10-bit (High 10) and High 4:2:2, and any 4K file: hardware rejects them;
  the player explains which profile is at fault.
- PNG/WebP/TIFF above 24 MP are refused with a typed message (whole-decode RAM
  cost). JPEG has no such limit.
- Track picker, subtitle delay, aspect modes, frame-rate matching.
- Search from the UI (the native `search` entry point exists and is unused).
- Copy/move/delete, progress tray, undo.
- Tier 2 USB: raw UMS, MBR/GPT, FAT/exFAT/NTFS userspace drivers. Note this TV's
  kernel has **no exFAT** and mounts NTFS read-only, so Tier 2 is required for
  exFAT sticks and any NTFS write.
- Accessibility (TalkBack labels), high-contrast and large-text modes.
- 1-hour soak, thermal test, ANR/leak checks.

## Next, in order

1. Cut the 10k end-to-end cost from 252–340 ms to under 200 ms (compact payload or
   columnar names instead of one JSON string of 10k objects).
2. Thumbnail pipeline (Rust decode to 256 px, priority queue by visibility,
   disk LRU cache) and wire it into the grid for images and video keyframes.
3. Search UI on top of the existing native search; then `core-index`.
4. Media probing + `MEDIA_MATRIX.md` from real runs on this TV.
5. Tier 2 USB read path (exFAT first — the OS cannot mount it here).
6. File operations with progress, cancel, resume.
7. Polish: baseline profile for cold start, TalkBack, banner/size trimming.

## Open risks

- **RAM**: 939 MB total, `low_ram=true`. Compose baseline is ~69 MB PSS. JPEG is
  decoded at a reduced DCT scale (no megapixel ceiling); PNG/WebP/BMP/TIFF/GIF are
  decoded whole and capped at 24 MP with a typed message.
- **32-bit only**: no arm64 wins available on this unit; the arm64/x86_64 libs are
  for other devices and the emulator.
- **Cold start ~1 s**: baseline profile not generated yet.
- **HDR**: HDR10/HLG advertised but no wide-colour mode; expect near-SDR results.
