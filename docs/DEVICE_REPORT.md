# DEVICE_REPORT — A1 recon

Captured from the physical unit over ADB on 2026-12-06.
Raw dumps: `recon/media_player_raw.txt`, screenshots in `recon/shots/`.

Device: `192.168.0.9:5555` (adb), plus a phone on `192.168.0.5:4444` that is **not** a
target and was not used for any timing.

## 1. Identity

| Field | Value |
|---|---|
| Model / device | TCL `Smart TV` / `C06` (`C06_2K_GB`) |
| SoC | **MStar MT5867** (`ro.board.platform=mt5867`, `Hardware: mt5867`) |
| Android | 11 (**API 30**), build `TCL/C06_2K_GB/C06:11/AR2101/AR17:user/release-keys` |
| Build type | `user` (not debuggable), release-keys |
| Characteristics | `tv` |
| Kernel | `Linux 4.19.116+` `armv7l` |
| GPU | Mali-G31, OpenGL ES 3.2 (Bifrost r25p1) |

## 2. CPU / ABI — this is a 32-bit TV

- `ro.product.cpu.abilist = armeabi-v7a,armeabi` — **no arm64-v8a**.
- 4 cores, Cortex-A55 (`CPU part 0xd05`), running in AArch32 mode.
- NEON, VFPv4, AES, SHA1/SHA2, CRC32 present.
- Implication: **armeabi-v7a is the only ABI that matters here.** arm64 and x86_64 are
  built for other devices/emulator, not for this unit. `target-cpu` tuning is limited to
  what is safe for A55 in 32-bit mode; no ARMv8 crypto instructions.
- A 32-bit process cannot map more than ~3 GB of address space, and this box has 939 MB
  of RAM anyway. All decoder memory budgets are computed against that.

## 3. Memory — the hard constraint

```
MemTotal:        939620 kB (917 MB)
MemAvailable:    298972 kB
dalvik.vm.heapsize: 512m
ro.config.low_ram: true
```

This is a **1 GB, low-RAM** device. Consequences that are now design rules:

- Thumbnails are capped at 256 px and decoded one at a time under a strict budget.
- No 100 MP image is ever fully decoded; the viewer must tile.
- Full-resolution RAW demosaic is a foreground, cancellable action only.
- Rust allocations for a listing are bounded; search result size is clamped (5000).
- The 512 MB Java heap means large Bitmaps are the enemy, not the Rust heap.

## 4. Display

| Property | Value |
|---|---|
| Resolution | 1280 × 720 (`wm size`) |
| Density | 213 dpi (≈1.33×) → ~960 × 540 dp |
| Refresh modes | 60 Hz and **50 Hz** (`supportedModes` ids 1, 2) |
| HDR types | `[2, 3]` = **HDR10 and HLG** |
| Max luminance | 500 cd/m² |
| Wide colour gamut | **false** (`wideColorGamut=false`) |
| Supported colour modes | `[0]` only (no wide-colour mode exposed) |
| HWC | `hdr10=true hlg=true hdr10plus=false dv=false` |

Interpretation for §4 of the spec:

- HDR10 and HLG can be *signalled* and the HWC claims support, but **the panel exposes no
  wide-colour mode**. Expect HDR to look close to SDR here. Plan: play HDR10/HLG natively,
  and be ready to tone-map when the panel cannot show it.
- **No HDR10+ and no Dolby Vision** on this unit. DV content must fall back to its base
  layer; HDR10+ dynamic metadata must be ignored, not blindly passed.
- 50 Hz mode exists, so auto-frame-rate matching for 25/50 fps PAL content is meaningful.
- 720p output: 1080p and 4K files are decoded then scaled — a real cost on this SoC.

## 5. Media codecs (`dumpsys media.player`, 1825 lines of raw output)

### Hardware (vendor `OMX.MS.*`, `hw-accelerated: 1`, rank 256)

Video: **AVC, HEVC, AV1, VP8, VP9, MPEG-2, MPEG-4 ASP, VC-1, H.263, MJPEG, AVS, FLV**
Audio: **AAC, AC-3, E-AC-3, MP1/MP2, WMA/WMA Pro, ADPCM**

Notable facts:

- **AV1 hardware decode exists** on a cheap 2021 TV — better than expected.
- **No DTS, no DTS-HD, no TrueHD, no Atmos decoder.** Those must be software-decoded,
  downmixed, or passed through to the HDMI sink. This is the single biggest audio gap.
- Secure variants exist for AVC/HEVC/VP9/AV1 (`*.secure`).
- The MStar decoders publish **no profile/level list** and no bit-depth attribute. The
  only attribute published is `size-range = 64x64-1920x1088`.
  → **The device can decode at most 1080p.** 4K files cannot be decoded in hardware.
  → **10-bit support cannot be proven from dumpsys**; it must be probed empirically by
  configuring MediaCodec with a 10-bit format and reading back the result (P4 work).
- Software decoders present: `c2.android.*` / `OMX.google.*` for AVC, HEVC, VP8, VP9,
  MPEG-4, H.263, VP9, FLAC, Opus, Vorbis, MP3, AAC, raw. HEVC software is bounded at
  5 Mbps in its published bitrate range, so 10-bit HEVC software playback is a last
  resort on this SoC, not a strategy.

### Audio sink

`dumpsys audio` shows an HDMI output device (index 400) alongside speaker/headphone/BT.
Passthrough potential for AC-3/E-AC-3 exists at the platform level; DTS/TrueHD
passthrough is unproven and must be tested with a receiver in P4.

## 6. Storage — the most consequential findings

```
sm list-volumes all:
  private mounted null
  emulated;0 mounted null
  public:8,1 mounted 3410D3CE10D394E8
```

| Volume | Path | Size | Free | Filesystem | Mount |
|---|---|---|---|---|---|
| Internal | `/storage/emulated/0` | 3.4 GB | 938 MB | FUSE over `/data` (ext4) | rw |
| USB (58 GB stick) | `/storage/3410D3CE10D394E8` | 58 GB | 31 GB | **NTFS** | **read-only** |

`/proc/mounts` for the stick:

```
/dev/block/vold/public:8,1 on /mnt/media_rw/3410D3CE10D394E8 type ntfs (ro,...)
```

### Kernel filesystem support (`/proc/filesystems`)

Present: `ext4`, `ext2`, `ext3`, `vfat`, `msdos`, **`ntfs`** (the old read-only driver),
`fuseblk`, `fuse`, `squashfs`, `ubifs`.

**Absent: `exfat`, `ntfs3`, `hfsplus`, `hfs`, `apfs`.**

Direct consequences:

1. This TV **cannot mount exFAT at all**. Any exFAT stick is invisible to Android here,
   which makes the Tier 2 userspace exFAT driver a *required* feature on this hardware,
   not a nice-to-have.
2. NTFS is mounted by the legacy kernel driver **read-only**. Write support for NTFS on
   this device can only come from Tier 2 (userspace), and only after it is proven safe.
3. FAT32/vfat is kernel-writable, so Tier 1 gives writes for FAT32 sticks.
4. There is no NTFS journal replay in this kernel driver, so a dirty NTFS volume must be
   treated as read-only and flagged in the UI.

### Measured storage speed

| Measurement | Result |
|---|---|
| Internal write, `dd` 64 MB | **106 MB/s** (page cache; sustained flash write will be lower) |
| `ls -1` internal, 11 entries | 51 ms |
| `ls -l` internal, 11 entries | 51 ms |
| `ls -1` USB NTFS, 5 entries | 64 ms |
| `ls -l` USB NTFS, 5 entries | 54 ms |

The flat `ls -1` vs `ls -l` cost shows the dominant term is the **FUSE round trip
(~20–30 ms)**, not per-entry `stat`. Warm listing of a small folder from the app measures
21–30 ms in `core-fs`; the first call of the process costs ~130–200 ms (cold .so, cold
FUSE). This drives two rules:

- Warm directory listing budget is achievable, but the **first** listing after launch
  needs a skeleton state, which the shell already shows.
- For the 10 000-entry budget, per-entry `stat` must still be avoided where possible;
  `d_type`-only traversal is the planned optimisation (see STATUS.md).

## 7. USB host

- `android.hardware.usb.host` feature is **present**.
- USB controller: `Mstar-udc`; `sys.usb.config=adb`.
- `/sys/bus/usb/devices` is not readable by `shell` (SELinux), so raw descriptor
  inspection needs the app's `UsbManager` path rather than adb shell probing.
- `android.hardware.hdmi.cec` present (useful later for one-remote power/input).

## 8. System features relevant to installation

- `android.software.leanback` and `android.software.leanback_only` present.
- **No `android.hardware.touchscreen` feature** — the manifest must keep touch optional,
  which it does.
- `/storage/emulated/0` is accessible as a real path, and `adb shell appops set --uid
  dev.vaultline.tv MANAGE_EXTERNAL_STORAGE allow` works on this build (verified).
  The Settings app on this TV is not guaranteed to expose the all-files screen, which is
  why the onboarding screen prints the adb command.

## 9. What this device cannot do (said plainly)

1. **No 4K decode.** Hardware caps at 1920×1088. 4K files are out of scope for smooth
   playback on this unit; software 4K decode on 4×A55 at 720p output is not viable.
2. **No exFAT mount by the OS.** Requires Tier 2.
3. **No DTS/TrueHD decoder.** Requires software decode/downmix or sink passthrough.
4. **No Dolby Vision, no HDR10+.** Base-layer/HDR10 fallback only.
5. **1 GB RAM, 32-bit.** Memory budgets are tight; large-image and RAW work must be
   tile-based and cancellable.

## 10. Tuning decisions taken from this report

| Decision | Reason |
|---|---|
| Ship armeabi-v7a as the primary ABI | Device has no 64-bit userspace |
| Cap thumbnails at 256 px, one decode at a time | 939 MB RAM, low-RAM flag |
| Avoid per-entry `stat` on big folders | FUSE round-trip dominated |
| Treat NTFS as read-only, always | Kernel mount is `ro`; userspace write unproven |
| Implement exFAT in Tier 2 | Kernel has no exFAT driver |
| HDR10/HLG play natively, tone-map otherwise | HWC advertises HDR but no wide-colour mode |
| Probe 10-bit HEVC/AV1 by configuration | Decoders publish no profile/level |
| 50 Hz mode available for PAL content | `supportedModes` includes 50 Hz |
