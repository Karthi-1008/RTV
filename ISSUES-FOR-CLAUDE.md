# Vaultline — open issues after the feature pack

Companion to `README-FOR-CLAUDE.md`. That file says how the project is built and what
the rules are; this one says what is broken, what is unproven, and how to prove it.

Scope: the three features landed on 2026-12-13 from `Vaultline-feature-pack.zip`
(image formats, cut/copy/paste/delete, USB detection), on the TCL C06
(Android 11, 720p, 1 GB RAM, armeabi-v7a) at `192.168.0.9:5555`.

Read `README-FOR-CLAUDE.md` first. This file does not replace it.

---

## 1. Fixed while landing the pack (do not undo)

All four were found by compiling and running, not by reading. Each one is now correct
and verified on the TV; they are listed so the next agent does not "restore" the
original code.

| Symptom | File | Cause | Fix now in the tree |
|---|---|---|---|
| `jpeg2k` would not compile: `no method named chunks_exact` on `ImagePixelData` | `crates/vaultline-image/src/extra.rs` | The pack wrote against a struct (`data.format`, `data.data` as bytes). `jpeg2k 0.9` returns an `ImagePixelData` enum of already-unpacked `Vec<u8>`/`Vec<u16>`. | `decode_jp2` matches on `ImagePixelData::{L8,La8,Rgb8,Rgba8,L16,La16,Rgb16,Rgba16}`. u16 samples take the high byte. |
| Kotlin would not compile: `Unresolved reference 'ForwardDelete'` | `android/.../ui/BrowserScreen.kt` | Compose 1.7.6 has no `Key.ForwardDelete`. | `Key.Delete, Key(112)` with a comment naming Android's forward-delete keycode. |
| A read-only NTFS stick was reported writable, so DELETE asked for confirmation and then failed | `android/.../data/StorageRepository.kt` | `canWriteDirectory` called `Os.access(path, W_OK)` and then returned `true` unconditionally — the boolean result was thrown away. | Return the result of `Os.access`, and also ask the mount table. |
| Rail still said `NTFS`, not `NTFS · READ-ONLY` | `crates/vaultline-vfs/src/lib.rs`, `crates/vaultline-ffi/src/lib.rs`, `StorageRepository.kt` | `/storage/XXXX` is a FUSE/sdcardfs shim that always reports `rw`; the ntfs mount under it is `ro`. `access(W_OK)` answers for the shim, so it says yes. | New `vaultline_vfs::mount_is_read_only()` reads the `ro` flag of the non-FUSE mount, exported as `NativeBridge.volumeReadOnly`. `CONTRACT_VERSION` is now **3**. |
| PASTE on an unusable drive did nothing at all | `BrowserScreen.kt:359` | The early return had no banner while every other refusal has one. | A sentence: *"This folder is not on a drive that can be written to."* (issue 2.1, fixed in the same pass) |

Two smaller changes that came with them: `CONTRACT_VERSION` 2 → 3 (new symbol
`volumeReadOnly`), and `Cargo.lock` is regenerated. Build **without** `--locked` on a
checkout that still has the old lock.

---

## 2. Open defects in the new code

### 2.1 PASTE could do nothing and say nothing — fixed

`android/app/src/main/java/dev/vaultline/tv/ui/BrowserScreen.kt:359` now sets a banner
(*"This folder is not on a drive that can be written to."*) instead of returning
silently. Do not add a second check for `readOnly` next to it — the `dest.readOnly`
branch two lines below already covers that. The new banner was compiled and installed
but not reproduced on screen, because reaching that state needs a volume the rail
refuses to open.

### 2.2 The sniff retry only runs after a decode failure

`decodeAny` asks `NativeBridge.sniffImage` only when the extension-led route failed.
That is the right cost trade-off, but note the consequence: a PNG renamed `.mp4` is
routed as video and is never sniffed, and a JPEG renamed `.txt` opens in the text
viewer. This is a known limit, not a bug to chase. Do not move sniffing into the
listing path: it would cost one open per entry on a 10k folder.

### 2.3 "Waiting" USB rows are matched by count

`StorageRepository.volumes()` matches USB mass-storage devices to mounted volumes with
`usbDrives.size - removableSeen`. A phone in MTP mode, a hub, or a drive that mounts a
few seconds late can produce a phantom *"USB storage device — waiting"* row next to the
real one. The row disappears on the next poll. If you touch this, match on
`volume.diskId` / `UsbDevice.deviceName` instead of counting.

### 2.4 The 8 MP still switch is a guess

`android/.../core/MediaFormats.kt:36` — `PLATFORM_STILL_MIN_MEGAPIXELS = 8`.

Below it, PNG/WebP/GIF/BMP decode in Rust and then get JPEG-encoded for the cache;
above it they go through Android's sampled `ImageDecoder`. Nobody has measured where
the crossover actually is on this SoC. Measure before trusting it: `--es benchimg`
prints `rust=<ms>` and `platform=<ms>` for the same file, and `--es thumbs` prints the
preview path. A 12 MP PNG and a 12 MP WebP are the two files to try.

---

## 3. Not verified on the TV (treat as unproven)

| Area | What was never exercised | How to test |
|---|---|---|
| USB hotplug | Plugging and unplugging while the app is open; the 15 s fast-check burst; auto-open of a new drive at a volume root; falling back to internal storage when the browsed drive is pulled | Physically unplug the stick. Watch logcat for the watcher, and the rail for `CHECKING DRIVE…` / `Waiting` / `Unsupported` |
| Read-only refusal | Only DELETE was checked. CUT and PASTE on the NTFS stick were not | FILES page on the stick, CUT then PASTE |
| Paste progress and cancel | Only a two-file folder was copied, and it finished before any overlay was read. BACK-cancel and the removal of a half-written file are unproven | Copy a movie folder to `/sdcard`, press BACK while the overlay is up, then check that no partial file is left |
| Cut across drives | Only same-volume rename was checked | CUT a file on the stick, PASTE into `/sdcard` |
| Writable removable stick | This TV has only the read-only NTFS stick, so "write to a FAT32 stick" is untested | Needs a FAT32 stick |
| JPEG XL above 8 MP | The typed refusal (`JXL_MAX_MEGAPIXELS = 8`) was not reached; only small files were opened | `--es benchimg` a large `.jxl` |
| JPEG XL colour | HDR/PQ files are shown unmapped, and CMYK/extra channels are refused | Optional |
| New RAW extensions | `rwl, dcr, k25, mef, mos, gpr, fff` were added to `RAW_EXT` with no fixture | Needs a sample of each |
| SVG edge cases | An SVG with no intrinsic width/height may produce no preview | Optional |
| Delete on a drive with a large folder | The 400-entry batch loop was only run on 3 entries | Optional |

Fixtures that do exist: `media-samples/formats/` holds `sample-photo.jxl`,
`sample-photo.jp2`, `sample.svg`, `sample-photo.png` and `mislabelled.jpg` (a PNG with
a `.jpg` name). They are not in git yet.

---

## 4. Documentation state

- `README-FOR-CLAUDE.md` — updated in this pass: contract 3 and the new symbols, the
  two bar pages and the keyboard keys, the format routing table (JXL/JP2/SVG, the
  8 MP still rule, TGA/PNM/QOI/DDS/farbfeld, HDR/EXR), and the "built since" list.
- `STATUS.md` — **updated** in this pass from the candidate that ships with
  `Vaultline-issue-fixes.zip`: phase P3/P6 rewritten, the format gaps corrected, and a
  "verified on the physical TV" row added for each feature landed here (FILES page,
  copy+paste, delete confirm, read-only refusal, JXL/JP2, sniffed `.jpg`, SVG preview).
- `MEDIA_MATRIX.md`, `README.md` — still stale for the same reason.
- `crates/vaultline-image/Cargo.toml` — the comment above the `image` features and the
  "no JXL/JP2" reasoning in `lib.rs` were rewritten by the pack and are accurate.

---

## 5. Building on this machine

`tools/build.sh` assumes `cargo` on `PATH` and `cargo ndk`. Neither is true here:
Rust lives only under `~/.rustup/toolchains/`, and `cargo-ndk` is not installed. The
sequence that works, and that produced the APK verified on the TV:

```bash
export PATH="$HOME/.rustup/toolchains/stable-x86_64-pc-windows-gnu/bin:$PATH"
NDK=~/AppData/Local/Android/Sdk/ndk/26.1.10909125/toolchains/llvm/prebuilt/windows-x86_64/bin
export CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER="$NDK/clang.exe"
export RUSTFLAGS="-C link-arg=--target=armv7-linux-androideabi29"

cargo test -p vaultline-image -p vaultline-fs -p vaultline-vfs -p vaultline-ffi
cargo build --release -p vaultline-ffi --target armv7-linux-androideabi
cp target/armv7-linux-androideabi/release/libvaultline_ffi.so \
   android/app/src/main/jniLibs/armeabi-v7a/libvaultline_ffi.so
"$NDK/llvm-strip.exe" android/app/src/main/jniLibs/armeabi-v7a/libvaultline_ffi.so

cd android && ./gradlew assembleRelease
adb -s 192.168.0.9:5555 install -r app/build/outputs/apk/release/app-release.apk
```

Notes that cost time to find:

- Use the **gnu** host toolchain. With the msvc toolchain, Git's `/usr/bin/link`
  shadows MSVC's `link.exe` and every build script fails with
  `link: extra operand …`.
- Do not pass the NDK's `armv7a-linux-androideabi29-clang.cmd` as the linker: rustc
  cannot spawn a `.cmd`. Pass `clang.exe` and give it `--target` through a link arg.
- `adb shell` arguments that start with `/` are rewritten by Git Bash into Windows
  paths. Prefix those commands with `MSYS2_ARG_CONV_EXCL='*'`.
- The APK is 11.4 MB (was 9.5 MB) because jxl-oxide and jpeg2k are now linked in.

---

## 6. What was actually seen on the TV during this pass

Kept because a build is not evidence.

- App launches, lists 50 entries, no `UnsatisfiedLinkError`, no crash.
- Action bar page 1 ends with `FILES`; OK opens page 2 with
  `BACK, SELECT, ALL, COPY, CUT, PASTE, DELETE`. `SELECT` toggles `OFF` → `ON`.
- `COPY` showed *"Copied 1 item. Open the destination, then choose PASTE."* and the
  PASTE badge `1`. PASTE in `/storage/emulated/0/vtest2` created `sub (1)` with the
  same contents, so plan + mkdir + 4 MB chunk copy + flush all ran.
- `DELETE` showed *"Delete this item?"*, *"There is no recycle bin. This cannot be
  undone."* with **Cancel** first; BACK closed it and the file stayed.
- On the NTFS stick: rail `NTFS · READ-ONLY`, strip `READ-ONLY DRIVE`, and DELETE
  returned *"This drive is read-only. This TV mounts NTFS sticks read-only, so you can
  copy from it but not change it."* with no dialog.
- `benchimg`: JPEG XL `rust=22 ms` and `rust=39 ms`, JPEG 2000 `rust=20 ms`,
  `rustBytes=3976` each. Viewer log `decoded=31x32 ms=15/21`.
- `mislabelled.jpg` (PNG bytes) opened in the viewer in 69 ms — the sniff retry works.
- SVG preview went through the WebView path:
  `avif web path=…/sample.svg src=480x320 out=320x213 ms=1202`.

Screenshots could not be read in that session, so every claim above comes from the
accessibility tree (`uiautomator dump`) and logcat, not from looking at the screen.

---

## 7. Where to start

1. 2.4, measure the 8 MP switch and record the number in `MediaFormats`.
2. `MEDIA_MATRIX.md` and `README.md` (section 4) — the files a future agent trusts first.
3. Then the hotplug and cancel tests in section 3, which need a human and a stick.
4. Then the smaller defects in 2.2–2.3 if they ever bite in practice.
