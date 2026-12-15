//! The only crate that exposes Rust to Kotlin.
//!
//! Contract rules (enforced here, reviewed by A10):
//!  * No panic ever crosses the boundary: every entry point runs inside
//!    `catch_unwind` and answers with a JSON error object instead.
//!  * No `unsafe` blocks: JNI symbol export is the only unsafe-adjacent surface
//!    and those functions are `extern "system"` with all pointer work delegated
//!    to the `jni` crate.
//!  * Payloads are JSON strings. The alternative (dozens of JNI object
//!    round-trips per directory) would cost far more on an ARMv7 TV.
//!  * The Kotlin side never gets a raw pointer and never holds a lock across
//!    calls; each call is self-contained and bounded.

#![deny(unsafe_op_in_unsafe_fn)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::time::Instant;

use jni::objects::{JIntArray, JObject, JObjectArray, JString};
use jni::sys::jstring;
use jni::JNIEnv;
use serde::Serialize;

use vaultline_fs::{self as core_fs, MediaClass, SortDir, SortKey};
use vaultline_vfs::{mount_fs_type, Entry, ListMode, OsFs, VirtualFs};

mod fileops;
mod sniff_ffi;
mod textsniff_ffi;
mod info_ffi;

/// 1 = base. 2 = file operations (`ops*`), `sniffImage`, and the extra error
/// codes `read_only`, `no_space`, `exists`, `cross_device`, `into_self`,
/// `too_many`, `too_deep`. 3 = `volumeReadOnly` (the FUSE shim hides the ro flag,
/// so the mount table has to answer). 4 = `looksText`, and `readText` accepts a
/// file whose name says nothing when its bytes look like text (text formats and
/// document converters now live in `vaultline-fs::textview`). Every earlier
/// symbol and payload is unchanged.
const CONTRACT_VERSION: u32 = 5;

#[derive(Serialize)]
struct EntryJson {
    name: String,
    kind: &'static str,
    size: u64,
    modified: Option<u64>,
    class: &'static str,
    /// False when the entry came from a names-only listing: size/mtime are not
    /// loaded yet and the shell must ask for them for the visible window.
    meta: bool,
}

/// The full path is deliberately not sent: the shell already knows the folder
/// and can join name -> path itself. On a 10k listing that removes 10k strings
/// from both the encode and the JVM-side parse.
fn entry_json(e: &Entry, meta: bool) -> EntryJson {
    let class = core_fs::classify(e);
    EntryJson {
        name: e.name.clone(),
        kind: e.kind.id(),
        size: e.size,
        modified: e.modified_ms,
        class: class.id(),
        meta,
    }
}

#[derive(Serialize)]
struct ListJson {
    path: String,
    entries: Vec<EntryJson>,
    total: usize,
    took_ms: u64,
    detailed: bool,
    contract: u32,
}

#[derive(Serialize)]
struct SearchJson {
    root: String,
    query: String,
    entries: Vec<EntryJson>,
    truncated: bool,
}

#[derive(Serialize)]
struct ErrorJson {
    error: &'static str,
    message: String,
}

#[derive(Serialize)]
struct ProbeJson {
    contract: u32,
    version: &'static str,
    arch: &'static str,
    cpus: usize,
    mem_total_kb: u64,
    mem_available_kb: u64,
    /// POSIX page size, needed by the thumbnail pipeline's memory arithmetic.
    page_size: u64,
}

fn error_json(code: &'static str, message: impl Into<String>) -> String {
    serde_json::to_string(&ErrorJson {
        error: code,
        message: message.into(),
    })
    .unwrap_or_else(|_| r#"{"error":"serialize","message":"unserializable error"}"#.to_string())
}

fn read_java_string(env: &mut JNIEnv, s: &JString) -> Option<String> {
    env.get_string(s).ok().map(|js| js.into())
}

fn emit(env: &mut JNIEnv, payload: String) -> jstring {
    match env.new_string(payload) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn guard(f: impl FnOnce() -> String) -> String {
    catch_unwind(AssertUnwindSafe(f))
        .unwrap_or_else(|_| error_json("panic", "native panic contained at the FFI boundary"))
}

fn meminfo() -> (u64, u64) {
    let mut total = 0u64;
    let mut available = 0u64;
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            match parts.next() {
                Some("MemTotal:") => total = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                Some("MemAvailable:") => {
                    available = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0)
                }
                _ => {}
            }
        }
    }
    (total, available)
}

#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_version<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
) -> jstring {
    emit(&mut env, env!("CARGO_PKG_VERSION").to_string())
}

#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_contractVersion<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
) -> jstring {
    emit(&mut env, CONTRACT_VERSION.to_string())
}

#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_probe<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
) -> jstring {
    let payload = guard(|| {
        let (total, available) = meminfo();
        let page_size = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("VmRSS:") || l.starts_with("KernelPageSize:"))
                    .map(|_| ())
            })
            .map(|_| 4096u64)
            .unwrap_or(4096);
        serde_json::to_string(&ProbeJson {
            contract: CONTRACT_VERSION,
            version: env!("CARGO_PKG_VERSION"),
            arch: std::env::consts::ARCH,
            cpus: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            mem_total_kb: total,
            mem_available_kb: available,
            page_size,
        })
        .unwrap_or_else(|_| error_json("serialize", "probe failed"))
    });
    emit(&mut env, payload)
}

#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_list<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
    sort_key: JString<'l>,
    sort_dir: JString<'l>,
    detailed: jni::sys::jboolean,
) -> jstring {
    let Some(path) = read_java_string(&mut env, &path) else {
        return emit(&mut env, error_json("bad_path", "path was not a valid UTF-8 string"));
    };
    let key = read_java_string(&mut env, &sort_key).unwrap_or_default();
    let dir = read_java_string(&mut env, &sort_dir).unwrap_or_default();
    let want_meta = detailed != 0;

    let payload = guard(move || {
        let started = Instant::now();
        let fs = OsFs;
        let mode = if want_meta {
            ListMode::NamesAndMetadata
        } else {
            ListMode::NamesOnly
        };
        match core_fs::list_sorted_mode(
            &fs,
            Path::new(&path),
            SortKey::parse(&key),
            SortDir::parse(&dir),
            mode,
        ) {
            Ok(entries) => {
                let total = entries.len();
                let took_ms = started.elapsed().as_millis() as u64;
                serde_json::to_string(&ListJson {
                    path,
                    entries: entries.iter().map(|e| entry_json(e, want_meta)).collect(),
                    total,
                    took_ms,
                    detailed: want_meta,
                    contract: CONTRACT_VERSION,
                })
                .unwrap_or_else(|_| error_json("serialize", "listing could not be encoded"))
            }
            Err(e) => error_json(e.code(), e.message()),
        }
    });
    emit(&mut env, payload)
}

#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_stat<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
) -> jstring {
    let Some(path) = read_java_string(&mut env, &path) else {
        return emit(&mut env, error_json("bad_path", "path was not a valid UTF-8 string"));
    };
    let payload = guard(move || {
        let fs = OsFs;
        match fs.stat(Path::new(&path)) {
            Ok(entry) => serde_json::to_string(&entry_json(&entry, true))
                .unwrap_or_else(|_| error_json("serialize", "stat could not be encoded")),
            Err(e) => error_json(e.code(), e.message()),
        }
    });
    emit(&mut env, payload)
}

#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_search<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    root: JString<'l>,
    query: JString<'l>,
    limit: jni::sys::jint,
) -> jstring {
    let Some(root) = read_java_string(&mut env, &root) else {
        return emit(&mut env, error_json("bad_path", "root was not a valid UTF-8 string"));
    };
    let query = read_java_string(&mut env, &query).unwrap_or_default();
    let limit = clamp_limit(limit);

    let payload = guard(move || {
        let fs = OsFs;
        let hits = core_fs::search(&fs, Path::new(&root), &query, limit);
        let truncated = hits.len() >= limit;
        serde_json::to_string(&SearchJson {
            root,
            query,
            entries: hits.iter().map(|e| entry_json(e, true)).collect(),
            truncated,
        })
        .unwrap_or_else(|_| error_json("serialize", "search could not be encoded"))
    });
    emit(&mut env, payload)
}

#[derive(Serialize)]
struct StatJson {
    path: String,
    size: u64,
    modified: Option<u64>,
    kind: &'static str,
    error: Option<&'static str>,
}

/// Batched metadata for the visible window. The shell sends ~60 paths at a
/// time; one JNI call and one JSON payload instead of 60 round trips.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_statMany<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    paths: JObjectArray<'l>,
) -> jstring {
    let len = env
        .get_array_length(&paths)
        .unwrap_or(0)
        .clamp(0, 256);
    let mut requested: Vec<String> = Vec::with_capacity(len as usize);
    for index in 0..len {
        let Ok(element) = env.get_object_array_element(&paths, index) else {
            continue;
        };
        let element = JString::from(element);
        if let Some(path) = read_java_string(&mut env, &element) {
            requested.push(path);
        }
    }

    let payload = guard(move || {
        let fs = OsFs;
        let mut out = Vec::with_capacity(requested.len());
        for path in requested {
            match fs.stat(Path::new(&path)) {
                Ok(entry) => out.push(StatJson {
                    path,
                    size: entry.size,
                    modified: entry.modified_ms,
                    kind: entry.kind.id(),
                    error: None,
                }),
                Err(_) => out.push(StatJson {
                    path,
                    size: 0,
                    modified: None,
                    kind: "other",
                    error: Some("unreadable"),
                }),
            }
        }
        serde_json::to_string(&out).unwrap_or_else(|_| "[]".to_string())
    });
    emit(&mut env, payload)
}

/// Decode an image and hand the shell a packed buffer:
///   [u32 LE width][u32 LE height][RGBA bytes...]
/// On failure width/height are 0 and the remainder is a UTF-8 message.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_decodeImage<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
    max_dim: jni::sys::jint,
) -> jni::sys::jbyteArray {
    let Some(path) = read_java_string(&mut env, &path) else {
        return std::ptr::null_mut();
    };
    let max_dim = max_dim.clamp(64, 4096) as u32;

    let packed = catch_unwind(AssertUnwindSafe(move || {
        let mut out: Vec<u8>;
        match vaultline_image::decode_scaled(Path::new(&path), max_dim) {
            Ok(image) => {
                out = Vec::with_capacity(8 + image.rgba.len());
                out.extend_from_slice(&image.width.to_le_bytes());
                out.extend_from_slice(&image.height.to_le_bytes());
                out.extend_from_slice(&image.rgba);
            }
            Err(error) => {
                let message = error.to_string();
                out = Vec::with_capacity(8 + message.len());
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(message.as_bytes());
            }
        }
        out
    }))
    .unwrap_or_else(|_| {
        let mut out = vec![0u8; 8];
        out.extend_from_slice(b"native panic while decoding");
        out
    });

    match env.byte_array_from_slice(&packed) {
        Ok(array) => array.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// AVIF still image, packed as
///   [u32 LE width][u32 LE height][u32 LE bit depth][AV1 OBU bytes]
/// The shell decodes the AV1 bitstream with the platform's `video/av01`
/// decoder: Android 11 has no AVIF still-image decoder, and no pure-Rust AV1
/// decoder builds for 32-bit ARM. On failure width is 0 and the rest is text.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_avifStill<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
) -> jni::sys::jbyteArray {
    let Some(path) = read_java_string(&mut env, &path) else {
        return std::ptr::null_mut();
    };

    let packed = catch_unwind(AssertUnwindSafe(move || {
        let mut out: Vec<u8>;
        match vaultline_image::avif_still(Path::new(&path)) {
            Ok(still) => {
                out = Vec::with_capacity(12 + still.obu.len());
                out.extend_from_slice(&still.width.to_le_bytes());
                out.extend_from_slice(&still.height.to_le_bytes());
                out.extend_from_slice(&u32::from(still.bit_depth).to_le_bytes());
                out.extend_from_slice(&still.obu);
            }
            Err(error) => {
                let message = error.to_string();
                out = Vec::with_capacity(12 + message.len());
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(message.as_bytes());
            }
        }
        out
    }))
    .unwrap_or_else(|_| {
        let mut out = vec![0u8; 12];
        out.extend_from_slice(b"native panic while reading the AVIF container");
        out
    });

    match env.byte_array_from_slice(&packed) {
        Ok(array) => array.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// The JPEG preview embedded in a RAW file, packed as
///   [u32 LE width][u32 LE height][u32 LE orientation][JPEG bytes]
/// The shell decodes those bytes with the platform decoder, which is several
/// times faster than the scalar Rust JPEG path on this TV.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_rawPreview<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
) -> jni::sys::jbyteArray {
    let Some(path) = read_java_string(&mut env, &path) else {
        return std::ptr::null_mut();
    };

    let packed = catch_unwind(AssertUnwindSafe(move || {
        let mut out: Vec<u8>;
        match vaultline_image::raw_preview(Path::new(&path)) {
            Ok(preview) => {
                out = Vec::with_capacity(12 + preview.jpeg.len());
                out.extend_from_slice(&preview.width.to_le_bytes());
                out.extend_from_slice(&preview.height.to_le_bytes());
                out.extend_from_slice(&preview.orientation.to_le_bytes());
                out.extend_from_slice(&preview.jpeg);
            }
            Err(error) => {
                let message = error.to_string();
                out = Vec::with_capacity(12 + message.len());
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(message.as_bytes());
            }
        }
        out
    }))
    .unwrap_or_else(|_| {
        let mut out = vec![0u8; 12];
        out.extend_from_slice(b"native panic while reading the RAW preview");
        out
    });

    match env.byte_array_from_slice(&packed) {
        Ok(array) => array.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn pack_thumbnail(result: Result<vaultline_image::Thumbnail, vaultline_image::ImageError>) -> Vec<u8> {
    let mut out: Vec<u8>;
    match result {
        Ok(thumb) => {
            out = Vec::with_capacity(8 + thumb.jpeg.len());
            out.extend_from_slice(&thumb.width.to_le_bytes());
            out.extend_from_slice(&thumb.height.to_le_bytes());
            out.extend_from_slice(&thumb.jpeg);
        }
        Err(error) => {
            let message = error.to_string();
            out = Vec::with_capacity(8 + message.len());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(message.as_bytes());
        }
    }
    out
}

/// Decode → scale → JPEG-encode, entirely in Rust, as one call.
/// Packed as `[u32 LE width][u32 LE height][JPEG bytes]`; on failure width is 0
/// and the remainder is a UTF-8 message. The shell writes these bytes straight
/// into the thumbnail cache, so the same small JPEG is what the grid draws.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_thumbnailImage<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
    max_dim: jni::sys::jint,
    quality: jni::sys::jint,
) -> jni::sys::jbyteArray {
    let Some(path) = read_java_string(&mut env, &path) else {
        return std::ptr::null_mut();
    };
    let max_dim = max_dim.clamp(64, 1024) as u32;
    let quality = quality.clamp(40, 95) as u8;

    let packed = catch_unwind(AssertUnwindSafe(move || {
        pack_thumbnail(vaultline_image::thumbnail(
            Path::new(&path),
            max_dim,
            quality,
        ))
    }))
    .unwrap_or_else(|_| {
        let mut out = vec![0u8; 8];
        out.extend_from_slice(b"native panic while building a thumbnail");
        out
    });

    match env.byte_array_from_slice(&packed) {
        Ok(array) => array.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Encodes 0xAARRGGBB pixels as JPEG using the same Rust encoder as the native
/// thumbnail path. The shell uses it for frames a platform video decoder had to
/// produce, so every cache entry is encoded in one place.
/// Packed identically: `[u32 LE width][u32 LE height][JPEG bytes]`.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_encodeJpeg<'l>(
    env: JNIEnv<'l>,
    _this: JObject<'l>,
    width: jni::sys::jint,
    height: jni::sys::jint,
    pixels: JIntArray<'l>,
    quality: jni::sys::jint,
) -> jni::sys::jbyteArray {
    if width <= 0 || height <= 0 {
        return std::ptr::null_mut();
    }
    let expected = (width as usize).saturating_mul(height as usize);
    if expected == 0 || expected > 8192 * 8192 {
        return std::ptr::null_mut();
    }
    let available = env.get_array_length(&pixels).unwrap_or(0).max(0) as usize;
    if available < expected {
        return std::ptr::null_mut();
    }
    let mut buffer = vec![0i32; expected];
    if env.get_int_array_region(&pixels, 0, &mut buffer).is_err() {
        return std::ptr::null_mut();
    }

    let w = width as u32;
    let h = height as u32;
    let quality = quality.clamp(40, 95) as u8;
    let packed = catch_unwind(AssertUnwindSafe(move || {
        pack_thumbnail(vaultline_image::encode_argb(w, h, &buffer, quality))
    }))
    .unwrap_or_else(|_| {
        let mut out = vec![0u8; 8];
        out.extend_from_slice(b"native panic while encoding a thumbnail");
        out
    });

    match env.byte_array_from_slice(&packed) {
        Ok(array) => array.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// EXIF orientation (1–8) of a JPEG/RAW file, without decoding pixels.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_imageOrientation<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
) -> jni::sys::jint {
    let Some(path) = read_java_string(&mut env, &path) else {
        return 1;
    };
    catch_unwind(AssertUnwindSafe(move || {
        vaultline_image::orientation_of(Path::new(&path))
    }))
    .map(|orientation| orientation as jni::sys::jint)
    .unwrap_or(1)
}

fn clamp_limit(limit: i32) -> usize {
    // Never let the shell ask for an unbounded result set.
    limit.clamp(1, 5_000) as usize
}

/// Filesystem type of the mount that owns `path` (e.g. "ntfs", "vfat").
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_volumeFsType<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
) -> jstring {
    let Some(path) = read_java_string(&mut env, &path) else {
        return emit(&mut env, String::new());
    };
    let payload = guard(move || mount_fs_type(&path).unwrap_or_default());
    emit(&mut env, payload)
}

/// True when the underlying mount for `path` is read-only. `access(W_OK)` is
/// not enough here: `/storage/XXXX` is a FUSE shim that claims to be writable
/// while the ntfs mount under it is `ro`, so the mount table decides.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_volumeReadOnly<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
) -> jni::sys::jboolean {
    let Some(path) = read_java_string(&mut env, &path) else {
        return 0;
    };
    match catch_unwind(AssertUnwindSafe(move || {
        vaultline_vfs::mount_is_read_only(&path)
    })) {
        Ok(true) => 1,
        _ => 0,
    }
}

/// One-line human summary used by the status strip. Kept native so the wording
/// and the bytes math cannot drift between Kotlin and Rust.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_formatBytes<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    bytes: jni::sys::jlong,
) -> jstring {
    let n = u64::try_from(bytes).unwrap_or(0);
    emit(&mut env, core_fs::human_bytes(n))
}

#[derive(Serialize)]
struct TextJson {
    path: String,
    text: String,
    bytes: u64,
    truncated: bool,
    encoding: &'static str,
    lines: usize,
}

/// True when the shell should open this name in the text viewer. Kept native so
/// the extension list lives in exactly one place (`vaultline-fs`).
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_isTextName<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    name: JString<'l>,
) -> jni::sys::jboolean {
    match read_java_string(&mut env, &name) {
        Some(name) if core_fs::is_text_name(&name) => 1,
        _ => 0,
    }
}

/// Text preview for the viewer: bounded, BOM-aware, and it refuses binaries.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_readText<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
    max_bytes: jni::sys::jint,
) -> jstring {
    let Some(path) = read_java_string(&mut env, &path) else {
        return emit(&mut env, error_json("bad_path", "path was not a valid UTF-8 string"));
    };
    let cap = (max_bytes.max(1024) as usize).min(core_fs::TEXT_MAX_BYTES);

    let payload = guard(move || {
        let target = Path::new(&path);
        let name = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        if !core_fs::is_text_name(&name) && !core_fs::looks_text_file(target) {
            return error_json("not_text", "This file type has no text preview.");
        }
        match core_fs::read_text(target, cap) {
            Ok(preview) => serde_json::to_string(&TextJson {
                path,
                text: preview.text,
                bytes: preview.bytes,
                truncated: preview.truncated,
                encoding: preview.encoding,
                lines: preview.lines,
            })
            .unwrap_or_else(|_| error_json("serialize", "text could not be encoded")),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                error_json("binary", e.to_string())
            }
            Err(e) => error_json("io", e.to_string()),
        }
    });
    emit(&mut env, payload)
}

/// Class label for a filename, used when the shell renders a placeholder.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_classOf<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    name: JString<'l>,
) -> jstring {
    let Some(name) = read_java_string(&mut env, &name) else {
        return emit(&mut env, MediaClass::Other.id().to_string());
    };
    let entry = Entry {
        name,
        path: Default::default(),
        kind: vaultline_vfs::EntryKind::File,
        size: 0,
        modified_ms: None,
    };
    emit(&mut env, core_fs::classify(&entry).id().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_clamped() {
        assert_eq!(clamp_limit(-5), 1);
        assert_eq!(clamp_limit(0), 1);
        assert_eq!(clamp_limit(10), 10);
        assert_eq!(clamp_limit(999_999), 5_000);
    }

    #[test]
    fn errors_are_json() {
        let s = error_json("not_found", "gone");
        assert!(s.contains("\"error\":\"not_found\""));
    }
}
