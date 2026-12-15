# STATUS — Vaultline

Updated 2026-12-13. Target device: TCL C06, MStar MT5867, Android 11, 720p, 1 GB RAM,
**armeabi-v7a only** (see `docs/DEVICE_REPORT.md`).

## Verified on the physical TV

| Capability | Evidence |
|---|---|
| Signed release APK installs and launches from LEANBACK_LAUNCHER | `recon/shots/v2_browse.png` |
| Rust core reached over JNI (version + JSON listing) | status strip shows native `core` timing; `v1.png` |
| Browse internal storage and the NTFS stick through real paths | `v1.png`, `v7_usb.png` |
| D-pad: focus move, open folder, BACK | `v2_browse.png` → `v2_entered.png` |
| **Action bar replaces the MENU key** (arrows + OK only) | LEFT to the rail, DOWN onto the bar, RIGHT×2, OK toggled ASC→DESC and the subtitle changed to `NAME ↓`; RIGHT, OK switched LIST→GRID |
| **Photo/video thumbnails** in grid and list | every visible cell had real pixel variance (stddev 27–97) and `thumb token=` logs show decoded sizes; 12 files cold in 3.9 s, warm pass 1–2 ms per tile |
| **AVIF previews** | all 9 samples in `Samples/` show a real thumbnail; in-grid cold decode 0.8–1.5 s via the AV1 decoder under 1920×1088 and 1–4.8 s through the hidden WebView above it, 1–4 ms from cache; PSS 82.4 MB after warming a mixed 16-file folder |
| **MPG and MXF previews** | 530 ms and 290 ms cold by decoding the first frame from the track (the platform retriever returns nothing for those containers); AVI and WMV stay glyphed because they report `video/x-unknown` |
| **Warm-ahead preview pass** | starts 1.5 s after a folder opens, warms up to 48 files ahead of the cursor, backs off whenever a visible tile is decoding; a folder of 16 mixed files is fully previewed about 6 s after a cold launch |
| Thumbnail disk cache | settings reported `32 files · 425 KB`; OK on the row cleared it to `0 files · Empty` |
| **One routing table** (`MediaFormats`) for grid, list and viewer, including the 8 MP rule | 96 MP stays on the platform path (805 ms), small JPEGs on Rust (110 ms); AVIF/TIFF/AVI/MPG/MXF files answer in 0–2 ms and write no cache entry |
| **No-preview files are remembered** | 10-bit H.264 `.mkv` 931 ms cold, AV1 296 ms cold → 1 ms on the next visit and after a force-stop (marker read at init) |
| Memory while browsing | 55.5 MB PSS idle → 81.2 MB after the 43-file grid → 87.2 MB with `img_100mp.jpg` open; caches trimmed 14→10 MB (previews) and 16→12 MB (viewer) |
| **Settings page**: values apply + persist | RIGHT changed Layout Grid→List, BACK showed `LIST · NAME`, force-stop + relaunch still `LIST` |
| Image viewer action bar (ZOOM/DETAILS/PREV/NEXT/CLOSE) | DOWN from fit opens the bar; DETAILS showed the IMAGE panel |
| **AVIF above the AV1 decoder's size** | 1920×1080 opens (1346 ms); 2048×1536 refused in 76 ms and 4000×6000 in 335 ms, both naming the size, the 1920×1088 limit and the `ffmpeg` line; the same 4000×6000 picture as JPEG opens in 667 ms |
| **AVIF in the viewer, drawn by the WebView's own decoder** | the 4000×6000 file draws full-screen in **987 / 1083 / 1084 ms** across three fresh launches (4000×6000 reported by the page) and **175 ms** on a reopen; 1280×720 in 540 ms cold and 38–97 ms warm; 10-bit, noise and truncated samples render; the same 7798 ms file through the old canvas path |
| **AVIF viewer memory** | 51.9 MB PSS idle with no WebView ever created → **90.3 MB** with the 24 MP picture on screen → **85.8 MB** 30 s after closing the viewer, when `image web release` logs (the old canvas rescue peaked at 104.7 MB); the Chromium renderer still lingers after `destroy()` |
| **D-pad and zoom over the WebView page** | NEXT stepped 4/6 → 5/6 → 6/6 with the page on screen; OK zoomed to 2× via the page's CSS transform, clipped inside the viewer box; BACK closed and released the page 30 s later; a 1280 px JPEG still decodes through `decodeAny` in 870 ms |
| Video player action bar (PLAY/−10s/+10s/INFO/CLOSE) | two DOWNs from playback focus the bar; labels present in the view tree |
| Deep-link extras while the app is running | second `am start --es path …` recreated the activity and navigated (was silently ignored under `singleTask`) |
| Grid and dense list modes, sort by name/size/date/type | `v3_list.png` (natural order `clip2` before `clip10`) |
| Unicode names render (Tamil, Arabic, emoji) and truncate cleanly | `v3_list.png` |
| Batched metadata for the visible window | sizes appear in grid, `v5_10k_warm.png` |
| Image viewer with Rust decode, OK=2× zoom, D-pad pan, next/prev | `v6_image.png`, `v6_image_zoom.png` |
| 96 MP JPEG opens at 1280×853 in 1082 ms; AVIF 656×369 in 713 ms; RAW 960×1280 in 366 ms | logcat `image token=p3/a3/r3` |
| 20 MP camera JPEG opens (scaled JPEG decode, EXIF orientation) | `recon/shots/v11_20mp.png`, decode log 1280×853 in 869 ms |
| Unsupported codec gets a specific message, not a raw Media3 dump | 10-bit H.264 → “High 10, decoder is 8-bit only” (`v10_tenbit.png`) |
| Text preview: UTF-8, UTF-16, 126-page log, binary refusal | `v15_text_md.png`, `v15_utf16.png`, `v15_biglog_p2.png`, `v15_binary.png` |
| **Documents open as text** (docs pack) | real samples from `Samples used anywhere/` in `/sdcard/Android/data/dev.vaultline.tv/files/DocsTest`: DOCX 20 ms (9 lines), EPUB 16 ms (18 lines), RTF 21 ms (290 lines), ext csv table 4 ms; a file with no extension opened as text in 12 ms (`looksText`) |
| **PDF viewer** (platform `PdfRenderer`) | `PDF_LoremIpsum_TwoPages_1.4.pdf` page 1/2 at 462×654 in 91 ms, whole-page and fit-width, `PdfViewer` bar shows PAGE 1 / 2 |
| **40-page PDF**: page keys, fit-width scroll, last-page clamp | page 2/40 in 35 ms, fit width 1280×1809 in 110 ms, screen changes after ↓, 38 × → stops at PAGE 40 / 40 |
| **Password-protected PDF** shows a message, no crash | `PDF_Locked_Password.pdf` → “This PDF is password-protected, so it cannot be shown.” |
| **Legacy Office and OpenDocument formats** open as text or table | real samples in `DocsTest/`: DOC 36 lines 30 ms, XLS 1501 lines table 207 ms, PPT 182 lines 99 ms; XLSX table 10 ms, PPTX 12 ms, ODT 6 ms, ODS table 6 ms |
| HEIC opens through the platform decoder when Rust has none | 1440×960 in 621 ms, `v16_heic.jpg` |
| 10-bit HEVC and 40 Mbps H.264 play | `v16_hevc10.jpg`, `v16_40mbps.jpg` |
| 41-file codec/profile/bitrate matrix measured on device | `docs/MEDIA_MATRIX.md`, raw `recon/matrix.txt` |
| AVIF opens through the TV's AV1 decoder | 656×369 in 773–855 ms (`recon/shots/avifx.png`) |
| Camera RAW opens from its embedded preview | CR2 4000×3000 preview → 960×1280 in 376 ms; NEF 567 ms; RAW without preview fails in 32 ms with a typed message |
| Big JPEG decode 3× faster | 96 MP 2528 → **817 ms**, 12 MP 1958 → **1057 ms** (`--es benchimg` comparison) |
| Converted 10-bit H.264 and 4K files play | `tools/convert-for-tv.sh` → `avc1.640029` 1080p, `play ready` on both |
| Video playback: 7.4 GB MKV from NTFS, hardware decode, chrome auto-hide | `v7_playing.png` |
| All-files permission onboarding with adb fallback copy | code path + `appops` grant verified |
| **FILES bar page** (SELECT/ALL/COPY/CUT/PASTE/DELETE) | page 1 ends with `FILES`; OK opened page 2 with all six labels; SELECT toggled `OFF`→`ON` |
| **Copy and paste a folder** | banner “Copied 1 item. Open the destination, then choose PASTE.”, PASTE badge `1`; pasting into another folder created `sub (1)` with the same contents (plan → mkdir → 4 MB chunks → flush) |
| **Delete asks first, Cancel focused** | “Delete this item?” · “There is no recycle bin. This cannot be undone.”, Cancel first; BACK closed it and the file stayed |
| **Read-only NTFS is refused, not attempted** | rail `NTFS · READ-ONLY`, strip `READ-ONLY DRIVE`, DELETE answered with the read-only sentence and no dialog (detected from the mount table via `volumeReadOnly`, contract 3) |
| **JPEG XL and JPEG 2000 open** | `benchimg` JXL 22–39 ms, JP2 20 ms, `rustBytes=3976`; viewer `decoded=31x32 ms=15/21`. `extra.rs` needed the `jpeg2k` `ImagePixelData` enum, not the struct the pack assumed |
| **A PNG named `.jpg` opens** | `mislabelled.jpg` (PNG bytes) opened in 69 ms: the sniff retry only runs after the extension route fails, so the normal path costs nothing |
| **SVG preview through the WebView** | `avif web path=…/sample.svg src=480x320 out=320x213 ms=1202` |
| **INFO key opens the file report** (info pack, contract 5) | `KEYCODE_INFO` (358) on the focused file in the browser: panel shows `FILE INFORMATION`, kind (`PDF`, `JPEG`, `ISOBMFF`, `ZIP`), GENERAL and the format sections; INFO or BACK closes it. Folders are skipped |
| **File report in every viewer** | PDF, text (CSV), image (JPEG) and video (MP4) viewers all open the panel on INFO; CH+/CH- scrolls it (screen changes); first BACK closes the panel, second BACK closes the viewer |
| **Media report with decoder check on the TV** | `sample.mp4`: GENERAL `MPEG-4 / mp42`, METADATA `HandBrake 0.9.4`, PLAYBACK ON THIS TV `Video #1 (video/avc) → OMX.MS.AVC.Decoder (hardware)`, `Audio #1 (audio/mp4a-latm) → c2.android.aac.decoder (software)` |
| **The remote's INFO key does not arrive as Compose `Key.Info`** | `input keyevent 358` did nothing until the handler also checked the raw `keyCode == 358`; the keyboard `I` key (37) worked before |
| **Panel focus inside a viewer** | an immediate `requestFocus()` was lost inside the viewer's focusable box (keys kept going to the viewer); waiting 80 ms before the request fixed it (log `info panel focus=Success`) |
| **Clickable INFO button in text and PDF viewers** | `TextViewer` and `PdfViewer` now end in an action bar (`ACTIONS · INFO · CLOSE · ▲ BACK TO FILES`); MENU (82) then OK (23) opened `FILE INFORMATION` for `TXT_LoremIpsum.txt` (GENERAL + TEXT: lines, words, characters, longest line) and `a4-portrait-vector-color.pdf` (GENERAL + DOCUMENT), DOWN scrolled the report, a pointer tap on INFO at (220, 675) opened it for `data.csv`, and BACK closed the panel before the viewer |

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
| APK size, default `tools/build.sh` (three ABIs) | 9.5 MB, 9,972,361 bytes (was 4.9 MB with one ABI, before the JPEG decoder and EXIF support) |
| APK size, three ABIs | see `tools/build.sh` output |

## Phase state

| Phase | State |
|---|---|
| P0 Recon + hello-world on TV | **Done** |
| P1 Foundations (workspace, FFI, build, design tokens) | **Done**, ADR-001 spike still open |
| P2 Browse (internal + OS-mounted USB, sort, views, focus, text preview) | **Partial** — browsing and text preview work; search UI and index not built; USB hotplug watcher built (`VolumeWatcher`) but its plug/unplug behaviour is **not yet verified on the TV** |
| P3 Images | **Partial** — viewer + decode: any-resolution JPEG (scaled, platform fast path ≥ 8 MP), EXIF orientation, PNG/GIF/WebP/BMP/ICO via Rust under 8 MP and the platform's sampled decoder from 8 MP up (no ceiling; the 8 MP switch is unmeasured), TGA/PNM/DDS/HDR/EXR/QOI/farbfeld/TIFF up to 24 MP whole-decode, **JPEG XL (≤ 8 MP, viewer only), JPEG 2000 (reduced-size decode), SVG (WebView)**, content sniffing when a name lies, HEIC through the platform decoder, AVIF previews through the platform AV1 decoder with the hidden-WebView rescue, AVIF viewing through a WebView `<img>` page, RAW through its embedded preview, **thumbnails for every one of those formats plus MPG/MXF video frames, with a warm-ahead pass and a memory + disk cache**; no AVI/WMV preview (their codec id is `video/x-unknown`) |
| P4 Video | **Partial** — Media3 hardware playback with decoder fallback, resume, seek, sidecar subtitles, codec-specific failure messages, 41-file measured matrix; HEVC Main10/AV1/VP9/MPEG-2/AVI verified; H.264 10-bit and 4:2:2 are hardware gaps; no HDR verification |
| P5 Raw USB (Tier 2) | **Not started** — NTFS is read through the kernel's read-only mount |
| P6 File operations | **Partial** — cut/copy/paste/delete with progress and cancel, never overwrites, read-only drives refused, via the FILES action-bar page and keyboard shortcuts; same-volume move, delete and a small copy verified on the TV; cancel, cross-drive move and writing to a writable stick **not yet verified**; no undo |
| P7 Polish | **Partial** — settings page (layout/sort/thumbnails/detail/quality/JPEG path/resume/timings/cache/reset) and the on-screen action bar that removes the MENU requirement are done; baseline profile, TalkBack and 1-hour soak are not |

## Explicit gaps (do not assume these work)

- Video thumbnails use the platform extractor, not Rust: this SoC has no usable
  software video decoder. AVI/MPEG-4 ASP returns no frame at all on this TV's
  `MediaMetadataRetriever`, so those tiles show the film glyph.
- AV1 video frames need ~1.15 s for their first preview (software decoder);
  they are cached afterwards, and AV1 video is still refused a preview.
  AVIF stills cost 0.8–1.5 s inside the AV1 decoder's size limit and 1–4.8 s
  through the hidden WebView above it; both are cached afterwards. Every other preview is under 0.5 s.
- Blurhash/skeleton placeholders while a preview decodes.
- The `img.tiff` fixture (a 32-bit TIFF the `tiff` crate rejects) has no
  preview or full decode; `pil_16bit.tiff` and `pil_rgb.tiff` both work.
- JPEG XL above 8 MP is refused with a typed message; JPEG XL, HDR and EXR have
  no grid preview; HDR/PQ JPEG XL is shown unmapped; SVG without an intrinsic size
  may get no preview. HEIC works through the Android platform decoder, and AVIF
  through the platform AV1 decoder, not Rust.
- RAW is shown from its embedded camera JPEG (what the camera LCD shows). Full
  demosaic, highlight recovery and colour matrices would need a `rawler`-class
  pipeline and far more RAM than this device has.
- HDR10/HLG signalling and tone mapping; Dolby Vision and HDR10+ are absent on
  this panel (HWC reports `dv=false`, `hdr10plus=false`).
- DTS/TrueHD/Atmos: no decoder on this TV. Measured: the video track still plays
  and the audio track is skipped (silent), rather than failing the whole file.
- H.264 10-bit (High 10) and High 4:2:2, and any 4K file: hardware rejects them;
  the player explains which profile is at fault.
- TIFF and the other Rust-only stills above 24 MP are refused with a typed message
  (whole-decode RAM cost). JPEG, JPEG 2000 and, via the platform decoder, large
  PNG/WebP/GIF/BMP/ICO have no such limit.
- Track picker, subtitle delay, aspect modes, frame-rate matching.
- Search from the UI (the native `search` entry point exists and is unused).
- Undo / recycle bin for delete. Writing to exFAT and NTFS sticks (read-only here).
- Unverified on the TV: BACK-cancel mid-copy and removal of the partial file, cross-drive
  cut, USB unplug/replug while open, CUT/PASTE refusal on the read-only stick.
- Tier 2 USB: raw UMS, MBR/GPT, FAT/exFAT/NTFS userspace drivers. Note this TV's
  kernel has **no exFAT** and mounts NTFS read-only, so Tier 2 is required for
  exFAT sticks and any NTFS write.
- Accessibility (TalkBack labels), high-contrast and large-text modes.
- 1-hour soak, thermal test, ANR/leak checks.

## Next, in order

1. Cut the 10k end-to-end cost from 252–340 ms to under 200 ms (compact payload or
   columnar names instead of one JSON string of 10k objects).
2. Search UI on top of the existing native search; then `core-index`.
3. Media probing + `MEDIA_MATRIX.md` from real runs on this TV.
4. Tier 2 USB read path (exFAT first — the OS cannot mount it here).
5. File operations with progress, cancel, resume.
6. Polish: baseline profile for cold start, TalkBack, banner/size trimming.

## Open risks

- **RAM**: 939 MB total, `low_ram=true`. Compose baseline is ~69 MB PSS. JPEG is
  decoded at a reduced DCT scale (no megapixel ceiling). Large PNG/WebP/GIF/BMP/ICO
  go through the platform's sampled decoder from 8 MP up (that switch point is a
  starting value, not a measurement). TIFF, TGA, PNM, QOI, DDS, farbfeld, HDR and
  EXR are decoded whole and capped at 24 MP with a typed message; JPEG 2000 decodes
  at reduced size; JPEG XL is capped at 8 MP because it renders in f32.
- **32-bit only**: no arm64 wins available on this unit; the arm64/x86_64 libs are
  for other devices and the emulator.
- **Cold start ~1 s**: baseline profile not generated yet.
- **HDR**: HDR10/HLG advertised but no wide-colour mode; expect near-SDR results.
