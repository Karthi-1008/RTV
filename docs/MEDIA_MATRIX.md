# MEDIA MATRIX — Vaultline on the TCL C06

Device: TCL C06, MStar MT5867, Android 11, 1280×720 panel, 939 MB RAM,
**armeabi-v7a only**. Decoder inventory: `docs/DEVICE_REPORT.md` §5.

Legend: **Verified** = observed on the TV in this build. **Not run** = no claim is
made; the capability exists in the platform but this app has not exercised it.

## Video

| Container / file | Video | Result | Evidence |
|---|---|---|---|
| MKV, 7.4 GB, 1080p | H.264 High **8-bit** | **Verified playing** — hardware `OMX.MS.AVC.Decoder`, chrome auto-hides | `recon/shots/v7_playing.png` |
| MKV, 1.7 GB, 1080p | H.264 8-bit | **Verified playing** | `recon/shots/v13_mkv.png` |
| MKV, 1080p50 | H.264 **High 10 (10-bit)** | **Rejected**: `NO_EXCEEDS_CAPABILITIES`. UI says it is 10-bit H.264 and that the decoder is 8-bit only | `recon/shots/v10_tenbit.png` |
| MP4 | H.264 8-bit | Not run | — |
| MKV | HEVC 8-bit | Not run (decoder present) | — |
| MKV | HEVC 10-bit / Main10 | Not run; the MStar decoders publish no profile list, so this needs a real probe | — |
| MKV | AV1, VP9, VP8, MPEG-2, VC-1, MPEG-4 ASP | Not run (decoders present) | — |
| any | **DTS, DTS-HD, TrueHD, Atmos** | No decoder on this TV. Playback will end in a typed error, never fake success | `docs/DEVICE_REPORT.md` §5 |
| any | 4K (any codec) | Out of range — the panel max is 1920×1088 | `docs/DEVICE_REPORT.md` |

### Why the 10-bit H.264 file cannot be fixed in software here

The TV exposes exactly one H.264 hardware decoder (`OMX.MS.AVC.Decoder`) and the
platform `c2.android.avc.decoder` software fallback. Neither advertises High 10
(profile_idc 110); MediaCodec answers `NO_EXCEEDS_CAPABILITIES` before a frame is
produced. There is no in-app workaround: a 1080p 10-bit software decoder on this
Cortex-A55 class SoC would not reach watchable frame rates. The honest behaviour
is the specific message the app now shows, plus this matrix entry.

Re-encoding is the supported path:

```
ffmpeg -i in.mkv -c:v libx264 -profile:v high -pix_fmt yuv420p -crf 18 -c:a copy out.mkv
```

## Images

| Format | Support | Notes |
|---|---|---|
| JPEG (baseline, progressive, 8-bit, CMYK) | **Yes, any resolution** | Decoded at a reduced DCT scale (1/8…1) instead of whole; a 20 MP photo opens without a 80 MB buffer |
| PNG, GIF (first frame), WebP, BMP, TIFF | Yes | Must be decoded whole, capped at 24 MP |
| EXIF orientation (tags 2–8) | Applied for JPEG | Portrait phone photos are not sideways |
| HEIC/HEIF, AVIF, JPEG XL, JPEG 2000, SVG | **No** | Typed message: decoder not in this build |
| DNG, CR2, CR3, NEF, ARW, RAF, ORF, RW2 and other RAW | **No** | Same typed message; RAW needs a dedicated pipeline, not a viewer fallback |

Measured on the TV:

| Case | Result |
|---|---|
| 5472×3648 (20 MP) JPEG → 1280×853 | 869 ms and 895 ms across two opens |
| 1200×800 PNG | instant (< 1 frame) |
| 33 KB JPEG | instant |
| 0-byte `.jpg` | Typed message: "The file is empty or truncated." |

## Subtitles

| Form | State |
|---|---|
| Sidecar `.srt` / `.ass` / `.vtt` next to the video | Verified in the player (`v7_playing.png` run) |
| Embedded subtitle tracks | Not yet — no track picker |
| PGS / VobSub image subtitles | No |

## Audio

AC-3, E-AC-3, AAC, MP3, FLAC, Opus, Vorbis are decoded by the platform. DTS and
TrueHD are not (see above). No passthrough UI yet.

## Storage containers

| Filesystem | State |
|---|---|
| ext4 / FUSE internal storage | Verified |
| NTFS (kernel, read-only) | Verified — listing, image decode, 7.4 GB playback |
| FAT32 via kernel | Not run |
| exFAT | **Unsupported by this kernel** — needs the Tier-2 USB path |
