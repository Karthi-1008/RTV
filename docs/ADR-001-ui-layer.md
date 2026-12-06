# ADR-001 — UI layer: Kotlin shell with a custom Compose TV surface

Status: **accepted**. Spike status: **not executed** (see "What is not proven").

## Context

The device report changed the assumptions the plan was written under:

- 1 GB RAM, `ro.config.low_ram=true`, 512 MB Java heap.
- 720p panel, 213 dpi, 4× Cortex-A55 running in **32-bit** mode.
- Hardware HEVC/AV1 up to 1080p; no DTS/TrueHD; HDR10/HLG signalled without a
  wide-colour mode.
- Leanback is the product surface; there is no touchscreen feature.

The requirement is a 10-foot interface with reliable D-pad focus, TalkBack,
10-bit/HDR video via MediaCodec, and hardware decode through Media3.

## Decision

Kotlin host process, Compose (foundation + ui only, no Material components) for
the UI, with a custom focus model. Rust owns listing, decoding, indexing, and
media probing; the shell owns only what Android requires: Activity lifecycle,
storage volumes, permissions, MediaCodec/Media3, and drawing.

Specifically:

- **No Material Design components.** Tokens, type scale, glyphs and focus ring
  are Vaultline's own (`VaultDesign.kt`, `Glyphs.kt`).
- **Focus is handled explicitly** by the screen: one focusable root, an index
  into the grid, and a `focusRequester` that never moves into a child. This makes
  focus restore after dialogs deterministic, which Compose's default traversal
  does not guarantee inside lazy grids on TV.
- **Media3/ExoPlayer plays video.** Rust does not decode video: hardware decode
  through MediaCodec is the only path that stays smooth on this SoC.

## Alternatives considered

1. **Slint on Android** — Rust-first, but its Android backend still needs a
   Kotlin/Java host and has no TV focus semantics or accessibility bridge. Text
   shaping and font fallback for Tamil/Arabic filenames would be our problem.
2. **egui + android-activity** — immediate-mode rendering would have to
   reimplement text input, IME, accessibility and subpixel text on a 720p TV.
   Also no Media3 surface integration without a second window stack.
3. **Flutter** — a third runtime competing for the 1 GB budget, plus platform
   channels for every native need.

The pure-Rust options move work *into* the constrained layer and leave the
platform-mandated parts (media, accessibility, permissions) in Kotlin anyway.

## Consequences

- Kotlin is deliberately thin: Activity, `StorageRepository`, `NativeBridge`,
  and drawing. All logic that can be tested without a screen lives in Rust.
- We must maintain our own TV focus, and we must test it on the device; Compose
  will not give it to us.
- Any Kotlin library used where Rust could do the job must be justified:
  - **Media3**: hardware decode, tunnelling, HDR signalling, subtitle rendering.
  - **Compose**: the platform's own rendering pipeline and accessibility tree.
  - **No image/thumbnail library**: decoding stays in Rust.

## What is not proven

The plan called for a pure-Rust UI spike (Slint / egui) before this decision.
**That spike was not run.** The decision above is based on measured device
constraints and on the required Media3/accessibility integration, not on a
head-to-head build. P1 exit should not be considered complete until either the
spike is run or this ADR is explicitly accepted as a constraint-driven decision.
