//! `looksText`: do the first bytes of this file look like text?
//!
//! The browser calls it on OK for a file whose name says nothing (no extension,
//! `.dat`, `.1`, `.conf.bak`) so it can still open in the text viewer. One 8 KB
//! read; the viewer itself decodes and refuses binaries again.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

use jni::objects::{JObject, JString};
use jni::JNIEnv;

use super::read_java_string;

#[no_mangle]
pub extern "system" fn Java_dev_vaultline_core_NativeBridge_looksText<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    path: JString<'l>,
) -> jni::sys::jboolean {
    let Some(path) = read_java_string(&mut env, &path) else {
        return 0;
    };
    let looks = catch_unwind(AssertUnwindSafe(|| {
        vaultline_fs::looks_text_file(Path::new(&path))
    }))
    .unwrap_or(false);
    u8::from(looks)
}
