package dev.vaultline.core

/**
 * The entire Rust boundary. Every call is synchronous and bounded; callers must
 * run them off the main thread. Payloads are JSON produced by `vaultline-ffi`.
 *
 * Renaming this object or any method breaks JNI symbol resolution at runtime —
 * see proguard-rules.pro.
 */
object NativeBridge {
    init {
        System.loadLibrary("vaultline_ffi")
    }

    external fun version(): String
    external fun contractVersion(): String
    external fun probe(): String
    external fun list(path: String, sortKey: String, sortDir: String, detailed: Boolean): String
    external fun stat(path: String): String
    external fun statMany(paths: Array<String>): String
    external fun search(root: String, query: String, limit: Int): String
    external fun volumeFsType(path: String): String
    external fun formatBytes(bytes: Long): String
    external fun classOf(name: String): String

    /** Packed [w][h][RGBA] on success; [0][0][message] on failure. */
    external fun decodeImage(path: String, maxDim: Int): ByteArray?

    /** True when this filename opens in the text viewer; list lives in Rust. */
    external fun isTextName(name: String): Boolean

    /** JSON text preview, or a JSON error object (binary / not_text / io). */
    external fun readText(path: String, maxBytes: Int): String?
}
