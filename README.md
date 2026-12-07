# Vaultline

A fast, D-pad-first file manager for Android TV, with a Rust core and a thin
Kotlin shell. Built and verified against a TCL C06 (MStar MT5867, Android 11,
720p, 1 GB RAM, 32-bit userspace).

## What works today

- Browses internal storage and OS-mounted USB volumes at real paths.
- Grid and dense list modes, natural sorting, sort by name/size/date/type.
- Custom TV focus ring and an on-screen **D-pad action bar** (UP, SORT, ORDER,
  LAYOUT, RESCAN, SETTINGS). The remote's MENU key is optional: every action is
  reachable with arrows and OK, because many TV remotes never send KEYCODE_MENU.
- **Thumbnails** in both grid and list, but only for formats this TV previews
  quickly: JPEG, PNG, GIF, WebP, BMP, HEIC/HEIF, camera RAW, and MP4/M4V/MOV/
  MKV/WebM/TS/FLV/WMV up to 1080p. AVIF, TIFF, AVI, MPG, MXF, AV1 video and 4K
  frames keep their class glyph instead, because each of those costs a second or
  more per cell on this SoC. `MediaFormats` is the single table that decides,
  for the grid, the list and the viewer alike (including the 8 MP switch to the
  platform JPEG decoder). Pixels come from Rust (the TV's hardware decoder for
  video) and are cached in memory and on disk; measured cold: JPEG 110 ms, PNG
  120 ms, WebP 116 ms, GIF 208 ms, RAW (CR2 442 ms, NEF 145 ms), H.264 frame
  299–402 ms, HEVC 346 ms, 96 MP JPEG 443 ms. A file that produces no preview is
  remembered (a zero-byte marker in the cache), so it answers in 1–2 ms next
  time instead of paying the decode again; scrolling back over a real preview
  also costs 1–2 ms (memory LRU).
- **Settings page**: layout, sort, order, thumbnails on/off, photo detail
  (960/1280/1600 px), fast JPEG path, thumbnail quality, video resume, timing
  strip, thumbnail-cache size and clear, reset. Values apply immediately and
  survive restarts.
- Real metadata (size, date, filesystem type, free space, read-only state).
- Image viewer, up to 96 MP. JPEG of any resolution opens at a reduced scale
  (96 MP in **0.8 s**, 12 MP in **1.1 s**), including progressive and CMYK; PNG,
  GIF, WebP, BMP, TIFF, ICO, TGA and PNM up to 24 MP; HEIC through the platform
  decoder; **AVIF through the TV's AV1 decoder** (0.8 s); **camera RAW** (CR2,
  NEF, ARW, DNG, ORF, RW2, …) from the JPEG preview inside the container
  (0.4 s); EXIF orientation; D-pad zoom, pan, next/previous.
- Files this TV genuinely cannot decode are named as such (10-bit H.264,
  4:2:2, 4K, DTS audio), and `tools/convert-for-tv.sh` converts them to what the
  panel plays. See `docs/COMPATIBILITY.md`.
- Text preview for `.txt`, `.md`, `.json`, `.log`, `.csv`, `.srt`, source code and
  similar: UTF-8/UTF-16 detection, paging, binary files refused with a reason.
- Video and audio playback through Media3 with the TV's hardware decoder, resume
  position, 10-second seek, sidecar `.srt/.ass/.vtt` subtitles, and a specific
  message when the TV lacks the decoder (e.g. 10-bit H.264). Measured on this
  hardware: H.264 8-bit 1–40 Mbps at 1080p60, HEVC Main10, AV1, VP9, MPEG-2/TS
  and MPEG-4 AVI all play; 10-bit/4:2:2 H.264 and 4K do not. Full table in
  `docs/MEDIA_MATRIX.md`.
- All-files-access onboarding, including the adb fallback for TVs whose Settings
  app has no such screen.

See `STATUS.md` for what is **not** built yet, with no optimism applied.

## Build and install

Requirements: Rust stable with the three Android targets, NDK 26.1, Android SDK
34, JDK 17, adb, and a connected TV.

```bash
# one command: Rust core -> signed release APK
./tools/build.sh

# build, install, launch, screenshot on the TV
ANDROID_SERIAL=192.168.0.9:5555 ./tools/run.sh
```

Useful environment variables:

| Variable | Meaning |
|---|---|
| `TARGETS` | Space-separated ABIs, default `armeabi-v7a arm64-v8a x86_64` |
| `ANDROID_SERIAL` | adb serial of the TV |
| `ANDROID_NDK_HOME` | NDK path if not under the default SDK |

The dev keystore is intentionally **not** committed. Create it once (the build
reads it from `android/app/vaultline-dev.jks`):

```bash
keytool -genkeypair -keystore android/app/vaultline-dev.jks \
  -storepass vaultline -keypass vaultline -alias vaultline \
  -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Vaultline Dev"
```

The first install needs storage access:

```bash
adb shell appops set --uid dev.vaultline.tv MANAGE_EXTERNAL_STORAGE allow
```

The app also offers a setup screen that tries the system settings route first.

Open a folder directly (used by QA and deep links):

```bash
adb shell am start -n dev.vaultline.tv/.MainActivity --es path /storage/3410D3CE10D394E8
```

## Compatibility

Some videos and audio do not play because the TV has no decoder for that
stream: 10-bit H.264 (High 10), **High 4:2:2 ("High 122")**, anything above
1080p, DTS/TrueHD audio, and WMV/RealMedia containers. The app names the stream
at fault and, for High 4:2:2/4:4:4, prints the conversion command to run.

Playing them on the TV itself is not possible. The hardware decoder is 8-bit
4:2:0 only, and a software decoder cannot keep up on one ARMv7 core with 939 MB
of RAM (1080p50 4:2:2 10-bit is typically 50-150 Mbps). Conversion therefore
runs on any machine with ffmpeg (PC, Mac, Linux, Termux):

```bash
tools/convert-for-tv.sh movie.mkv           # -> movie.tv.mp4
tools/convert-for-tv.sh movie.mkv out.mp4   # explicit output name
tools/convert-for-tv.sh /path/to/folder     # every video in the folder
HW=1 tools/convert-for-tv.sh clip.mxf       # GPU encoder if available (faster)
PRESET=fast CRF=21 tools/convert-for-tv.sh long.mkv   # speed/quality knobs
```

Output is **H.264 High, 8-bit 4:2:0, at most 1920x1080, original frame rate
kept, BT.709 colour tags kept, AAC stereo**, with the index at the front of the
MP4. Already-converted `*.tv.mp4` files are skipped, and existing outputs are
never overwritten. Copy the result to the TV or USB stick and open it as usual.

Verified: a 1080p50 High 4:2:2 10-bit file converts to High / yuv420p /
1920x1080 / 50 fps. 10-bit H.264 and 4K files were verified playing on the TV
after conversion. Full reasoning in `docs/COMPATIBILITY.md`, measured matrix in
`docs/MEDIA_MATRIX.md`.

## Tests and benchmarks

```bash
cargo test --workspace          # host unit tests (sort, classify, errors, sizes)
cargo clippy --workspace -- -D warnings
```

Both image decoders timed on the same file (used to choose the fast path):

```bash
adb shell am start -n dev.vaultline.tv/.MainActivity \
  --es benchimg /sdcard/Android/data/dev.vaultline.tv/files/MediaTest/img_100mp.jpg \
  --es token bench1
adb logcat -d | grep "benchimg token=bench1"
```

Thumbnail pipeline timing, cold pass + warm pass, one log line per file:

```bash
adb shell am start -n dev.vaultline.tv/.MainActivity \
  --es thumbs /sdcard/Android/data/dev.vaultline.tv/files/ThumbTest --es token t1
adb logcat -d | grep "thumb token=t1"
```

On-device listing benchmark (runs the real core on the TV, including FUSE/NTFS):

```bash
cargo ndk --platform 29 -t armv7-linux-androideabi build --release --bin vaultline-bench
adb push target/armv7-linux-androideabi/release/vaultline-bench /data/local/tmp/
adb shell chmod 755 /data/local/tmp/vaultline-bench
adb shell /data/local/tmp/vaultline-bench /sdcard/Android/data/dev.vaultline.tv/files/bench10k 7
```

## Layout

```
crates/
  vaultline-vfs/    VirtualFs trait + OS-backed implementation, mount fs type
  vaultline-fs/     classify, natural sort, listing, search, size formatting
  vaultline-image/  bounded image decode, RAW preview extraction, AVIF container
  vaultline-ffi/    the only JNI surface, panic-contained
  vaultline-bench/  on-device benchmark binary
android/app/        Kotlin shell: Activity, storage, Media3, Compose UI
                    (AvifStill.kt drives the platform AV1 decoder;
                     ThumbnailStore.kt is the memory + disk preview cache;
                     SettingsScreen.kt / ActionBar.kt are the new UI surfaces)
docs/               device report, ADRs, MEDIA_MATRIX, COMPATIBILITY
recon/              raw device dumps and TV screenshots
tools/              build.sh, run.sh, convert-for-tv.sh, matrix.sh,
                    make_images.py, make_raw.py,
                    check_grid_pixels.py (verifies previews in a screenshot)
```

## Licensing

Apache-2.0 for this repository. Third-party notices and patent caveats are in
`NOTICE.md`.
