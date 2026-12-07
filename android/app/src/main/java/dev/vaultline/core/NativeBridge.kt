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

    /** AVIF still: [w][h][bit depth][AV1 OBU bytes], or [0][0][0][message]. */
    external fun avifStill(path: String): ByteArray?

    /** RAW preview: [w][h][EXIF orientation][JPEG bytes], or [0][0][0][message]. */
    external fun rawPreview(path: String): ByteArray?

    /** EXIF orientation 1–8 without decoding pixels; 1 when absent. */
    external fun imageOrientation(path: String): Int

    /**
     * Decode → scale → JPEG-encode in Rust, in one call.
     * Packed [w][h][JPEG bytes]; [0][0][message] on failure.
     */
    external fun thumbnailImage(path: String, maxDim: Int, quality: Int): ByteArray?

    /**
     * JPEG-encode 0xAARRGGBB pixels in Rust: [w][h][JPEG bytes].
     * Used for frames that a platform video decoder had to produce.
     */
    external fun encodeJpeg(width: Int, height: Int, pixels: IntArray, quality: Int): ByteArray?

    /** True when this filename opens in the text viewer; list lives in Rust. */
    external fun isTextName(name: String): Boolean

    /** JSON text preview, or a JSON error object (binary / not_text / io). */
    external fun readText(path: String, maxBytes: Int): String?
}
