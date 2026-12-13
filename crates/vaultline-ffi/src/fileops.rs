//! JNI exports for file operations (contract version 2).
//!
//! Same rules as the rest of the crate: every entry runs inside `guard`, every
//! answer is a JSON string, nothing holds state between calls. The shell drives
//! the loops (plan → mkdir/copy chunks → delete batches), which is how progress
//! and cancel work without Rust ever calling back into Kotlin.

use std::path::{Path, PathBuf};

use jni::objects::{JObject, JObjectArray, JString};
use jni::sys::{jboolean, jint, jlong, jstring};
use jni::JNIEnv;
use serde::Serialize;

use vaultline_fs::ops::{self, OpsError};

use super::{emit, error_json, guard, read_java_string};

fn ops_error(error: &OpsError) -> String {
    error_json(error.code(), error.message.clone())
}

#[derive(Serialize)]
struct PlanItemJson {
    src: String,
    dst: String,
    dir: bool,
    size: u64,
    top: bool,
}

#[derive(Serialize)]
struct PlanJson {
    items: Vec<PlanItemJson>,
    total_bytes: u64,
    files: usize,
    dirs: usize,
    skipped: usize,
}

/// Plans a copy or move. `shallow` skips folder contents (enough for a
/// same-drive move, which is a rename).
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_opsPlanCopy<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    sources: JObjectArray<'l>,
    dest_dir: JString<'l>,
    shallow: jboolean,
) -> jstring {
    let Some(dest) = read_java_string(&mut env, &dest_dir) else {
        return emit(&mut env, error_json("bad_path", "destination was not valid UTF-8"));
    };
    let len = env.get_array_length(&sources).unwrap_or(0).clamp(0, 4096);
    let mut list: Vec<PathBuf> = Vec::with_capacity(len as usize);
    for index in 0..len {
        let Ok(element) = env.get_object_array_element(&sources, index) else {
            continue;
        };
        let element = JString::from(element);
        if let Some(path) = read_java_string(&mut env, &element) {
            list.push(PathBuf::from(path));
        }
    }

    let payload = guard(move || match ops::plan_copy(&list, Path::new(&dest), shallow != 0) {
        Ok(plan) => serde_json::to_string(&PlanJson {
            total_bytes: plan.total_bytes,
            files: plan.files,
            dirs: plan.dirs,
            skipped: plan.skipped,
            items: plan
                .items
                .into_iter()
                .map(|item| PlanItemJson {
                    src: item.src.to_string_lossy().into_owned(),
                    dst: item.dst.to_string_lossy().into_owned(),
                    dir: item.is_dir,
                    size: item.size,
                    top: item.top,
                })
                .collect(),
        })
        .unwrap_or_else(|_| error_json("serialize", "plan could not be encoded")),
        Err(e) => ops_error(&e),
    });
    emit(&mut env, payload)
}

#[derive(Serialize)]
struct ChunkJson {
    copied: u64,
    done: bool,
}

/// Copies at most `max_bytes` of one file from `offset`. `sync` flushes the
/// finished file to the device (use it for removable destinations).
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_opsCopyChunk<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    src: JString<'l>,
    dst: JString<'l>,
    offset: jlong,
    max_bytes: jint,
    sync: jboolean,
) -> jstring {
    let (Some(src), Some(dst)) = (
        read_java_string(&mut env, &src),
        read_java_string(&mut env, &dst),
    ) else {
        return emit(&mut env, error_json("bad_path", "path was not valid UTF-8"));
    };
    let offset = u64::try_from(offset).unwrap_or(0);
    let max_bytes = usize::try_from(max_bytes).unwrap_or(0);

    let payload = guard(move || {
        match ops::copy_chunk(Path::new(&src), Path::new(&dst), offset, max_bytes, sync != 0) {
            Ok(result) => serde_json::to_string(&ChunkJson {
                copied: result.copied,
                done: result.done,
            })
            .unwrap_or_else(|_| error_json("serialize", "chunk result could not be encoded")),
            Err(e) => ops_error(&e),
        }
    });
    emit(&mut env, payload)
}

#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_opsMkdir<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
) -> jstring {
    let Some(path) = read_java_string(&mut env, &path) else {
        return emit(&mut env, error_json("bad_path", "path was not valid UTF-8"));
    };
    let payload = guard(move || match ops::make_dir(Path::new(&path)) {
        Ok(()) => r#"{"ok":true}"#.to_string(),
        Err(e) => ops_error(&e),
    });
    emit(&mut env, payload)
}

#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_opsRename<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    src: JString<'l>,
    dst: JString<'l>,
) -> jstring {
    let (Some(src), Some(dst)) = (
        read_java_string(&mut env, &src),
        read_java_string(&mut env, &dst),
    ) else {
        return emit(&mut env, error_json("bad_path", "path was not valid UTF-8"));
    };
    let payload = guard(move || match ops::rename_path(Path::new(&src), Path::new(&dst)) {
        Ok(()) => r#"{"ok":true}"#.to_string(),
        Err(e) => ops_error(&e),
    });
    emit(&mut env, payload)
}

#[derive(Serialize)]
struct DeleteJson {
    removed: usize,
    done: bool,
}

/// Removes up to `budget` entries at or below `path`; call until `done`.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_opsDeleteBatch<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
    budget: jint,
) -> jstring {
    let Some(path) = read_java_string(&mut env, &path) else {
        return emit(&mut env, error_json("bad_path", "path was not valid UTF-8"));
    };
    let budget = usize::try_from(budget).unwrap_or(1);
    let payload = guard(move || match ops::delete_batch(Path::new(&path), budget) {
        Ok(batch) => serde_json::to_string(&DeleteJson {
            removed: batch.removed,
            done: batch.done,
        })
        .unwrap_or_else(|_| error_json("serialize", "delete result could not be encoded")),
        Err(e) => ops_error(&e),
    });
    emit(&mut env, payload)
}
