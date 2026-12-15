//! `mediaInfo`: the MediaInfo-style report for one file, as JSON.
//!
//! Payload: `{"kind":"mp4","needs_platform":true,"sections":[{"title":"General",
//! "fields":[["Format","MPEG-4"],...]},...]}`. Same rules as every other export:
//! inside `guard`, one JSON string out, no state kept between calls.

use std::path::Path;

use jni::objects::{JObject, JString};
use jni::sys::jstring;
use jni::JNIEnv;

use super::{emit, error_json, guard, read_java_string};

#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_mediaInfo<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
) -> jstring {
    let Some(path) = read_java_string(&mut env, &path) else {
        return emit(&mut env, error_json("bad_path", "path was not valid UTF-8"));
    };
    let payload = guard(move || {
        let report = vaultline_info::inspect(Path::new(&path));
        serde_json::to_string(&report).unwrap_or_else(|_| error_json("serialize", "report could not be encoded"))
    });
    emit(&mut env, payload)
}
