# NOTICE

Vaultline itself is Apache-2.0. This file lists what the current build actually
contains and the patent/licensing traps that apply to formats we handle or plan
to handle. It is a hand-maintained summary, not yet a generated SBOM; adding
`cargo-about`/`licensee` output to CI is a P7 item.

## Bundled in the APK

| Component | Licence | Notes |
|---|---|---|
| Rust `jni`, `jni-sys`, `cesu8`, `combine`, `log`, `thiserror` | MIT or Apache-2.0 | JNI boundary |
| Rust `serde`, `serde_json`, `itoa`, `ryu`, `memchr` | MIT or Apache-2.0 | JSON payloads |
| Rust `image` and its format backends (zune-jpeg, png, gif, image-webp, tiff) | MIT / Apache-2.0 | Decoder for the image viewer |
| Kotlin standard library | Apache-2.0 | |
| AndroidX core, activity, lifecycle, Compose UI/foundation | Apache-2.0 | |
| AndroidX Media3 / ExoPlayer | Apache-2.0 | Hardware playback path |
| IBM Plex Sans Condensed, IBM Plex Mono | SIL Open Font License 1.1 | Bundled in `res/font` |

Font licence text: https://scripts.sil.org/OFL

## Patent-encumbered formats

These are **not** bundled today. Each needs a decision before it ships.

- **HEVC / H.265, HEIC/HEIF.** HEVC decoding on this TV uses the vendor's
  hardware decoder through Android; that is the platform's licence, not ours.
  Shipping a software HEVC decoder (for 10-bit 4K or HEIC) means carrying a
  patent licence obligation. libheif is LGPL and also HEVC-encumbered.
- **Dolby Vision / Dolby Atmos.** Not supported on this unit (`dv=false`). Do not
  advertise support. Any Dolby-branded path requires a Dolby licence.
- **DTS / DTS-HD.** No decoder exists on this TV. Software DTS decoding is
  patent-encumbered; passthrough to a licensed sink is the only safe route.
- **AAC / MP3 / AC-3.** Decoded by the device's own MediaCodec modules.
- **AV1.** Royalty-free; the hardware decoder here supports it.

## Generated test assets

`recon/` contains device screenshots and synthetic test images generated with
ffmpeg for verifying the viewer. They are development artifacts, not shipped.
