//! `sniffImage`: what the first bytes of a file say it is.
//!
//! The shell calls this only after a decode by extension has failed (or when the
//! extension is unknown), so a mislabelled file still opens without every
//! thumbnail paying for an extra read.

use std::path::Path;

use jni::objects::{JObject, JString};
use jni::sys::jstring;
use jni::JNIEnv;

use super::{emit, guard, read_java_string};

/// Returns an id from `vaultline_image::sniff::ImageKind::id` ("jpeg", "png",
/// "jxl", "svg", …) or "unknown"; "error" when the file cannot be read.
#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_sniffImage<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
) -> jstring {
    let Some(path) = read_java_string(&mut env, &path) else {
        return emit(&mut env, "error".to_string());
    };
    let payload = guard(move || match vaultline_image::sniff::sniff_file(Path::new(&path)) {
        Ok(kind) => kind.id().to_string(),
        Err(_) => "error".to_string(),
    });
    emit(&mut env, payload)
}
