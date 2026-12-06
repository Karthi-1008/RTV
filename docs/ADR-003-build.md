# ADR-003 — Build and release configuration

Status: **accepted**.

## Decision

- **cargo-ndk + Gradle wrapper**, one command: `tools/build.sh` (Rust → APK) and
  `tools/run.sh` (build → install → launch → screenshot).
- Targets: `armeabi-v7a` (the real TV), `arm64-v8a` and `x86_64` for other
  devices/emulator. NDK 26.1.10909125, platform 29 (minSdk 29).
- Release: `lto = "fat"`, `codegen-units = 1`, `opt-level = 3`, `strip = "symbols"`,
  `panic = "unwind"` (see ADR-002), R8 + resource shrinking enabled.
- Signing: a **development** keystore at `android/app/vaultline-dev.jks`
  (`vaultline`/`vaultline`). It is not a production key and is excluded from git.
- Manifest: LEANBACK_LAUNCHER plus LAUNCHER, 320×180 banner, leanback and
  touchscreen features both `required="false"`, `largeHeap="false"`.

## Why these choices

- **No arm64 for this unit.** The TV reports only `armeabi-v7a`; shipping arm64
  is for other hardware, not an optimization for this one.
- **R8 on.** The APK is 4.9 MB with one ABI; the app has no reflection besides
  JNI, so shrinking is safe if the keep rules hold. Verified by launching the
  release build on the TV, not by assuming.
- **panic = unwind.** Slightly larger code, but it lets the FFI boundary contain
  a panic instead of killing the app on a corrupt file.
- **No baseline profile yet.** Cold start is ~1 s. Generating one is a P7 item.
- **Gradle wrapper generated with `--no-validate-url`** because this machine's
  JVM cannot reach `services.gradle.org` for the HEAD pre-flight; the
  distribution itself is already in the local Gradle cache. Builds are otherwise
  normal and use the wrapper's pinned 8.7 distribution.

## Consequences

- Configuration cache is disabled (`android.gradle.configuration-cache=false`);
  AGP 8.5 + Kotlin 2.0 works, but this was not tuned for build speed yet.
- `local.properties` holds the SDK path for this machine and is git-ignored.
- The dev keystore must be replaced before any real distribution.
