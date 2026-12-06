# ADR-002 — Rust/Kotlin boundary: plain JNI with JSON payloads

Status: **accepted**. Contract version: **1** (`NativeBridge.contractVersion`).

## Context

The boundary has to be fast on a 32-bit ARMv7 TV, safe against panics, and
cheap to evolve while the crates are still moving. The plan named UniFFI as
preferred, JNI as the fallback.

## Decision

JNI, declared by hand on the Kotlin side (`dev.vaultline.core.NativeBridge`) and
exported from `vaultline-ffi`, with **JSON strings** as the payload format for
listings and typed binary packing for pixels.

Rules:

- Every entry point is wrapped in `catch_unwind`; a panic returns a JSON error
  object with `error: "panic"`, never an abort across the boundary.
- Release profile keeps `panic = "unwind"` for exactly this reason. Changing it
  to `panic = "abort"` would remove the safety net.
- No raw pointers cross the boundary. Strings go in/out through `JNIEnv`; image
  data comes back as a byte array with an explicit little-endian header.
- All calls are synchronous and bounded. The shell runs them on `Dispatchers.IO`.
  Result sizes are clamped (search ≤ 5000, batch stat ≤ 256 paths).
- The full path is **not** sent for each entry: the shell joins folder + name.
  That removed 10,000 strings from a 10k listing's encode and parse.
- Symbol names are part of the ABI; `proguard-rules.pro` keeps the class and its
  native methods.

## Why not UniFFI (yet)

- UniFFI adds a codegen step and a generated Kotlin file that must be regenerated
  and reviewed on every contract change; on Windows the bindgen session is extra
  toolchain surface for no gain at this stage.
- UniFFI's async support would help later (watch events, progress streams), but
  those will be modelled as polling/batching first, which suits a 1 GB device.
- Revisit when: file operations need progress callbacks, or the contract exceeds
  roughly a dozen call sites.

## Consequences

- Hand-written JNI names must match Kotlin exactly. A rename breaks at runtime,
  so the ProGuard rule and a smoke test on device are mandatory.
- JSON costs allocations. Measured: 10k listings are 128 ms in the core; JSON
  encode + JVM parse was 284 ms end-to-end before the payload trim. If end-to-end
  stays above 200 ms, the next step is a compact binary frame for listings, not a
  different FFI mechanism.
- Adding a field is backwards-compatible (Kotlin uses `opt*`); removing one
  requires a contract bump.
