package dev.vaultline.tv.core

import android.graphics.BitmapFactory

/**
 * The one place that decides how a file is decoded.
 *
 * Both the grid/list previews ([ThumbnailStore]) and the full-screen viewer
 * (`ImageViewer`) ask this object, so a format cannot be routed two different
 * ways, and the 8 MP switch to the platform JPEG decoder is a single rule
 * instead of a copy in each file.
 *
 * The preview table only contains what was measured as fast on this TV
 * (see `docs/MEDIA_MATRIX.md`). Formats that are slow or cannot produce a
 * frame get no thumbnail at all — the cell keeps its class glyph — because a
 * preview that takes a second per cell is worse than no preview. They still
 * open normally in the viewer.
 */
object MediaFormats {
    /**
     * Above this pixel count the platform's NEON libjpeg-turbo (with DCT
     * scaling) beats the scalar Rust decoder. Measured 3–4× on a 96 MP photo.
     * Below it, Rust owns the decode.
     */
    const val PLATFORM_JPEG_MIN_MEGAPIXELS = 8L

    val JPEG_EXT = setOf("jpg", "jpeg", "jpe")

    /** Still formats the platform decodes but Rust does not carry a decoder for. */
    val PLATFORM_IMAGE_EXT = setOf("heic", "heif")

    /** AVIF stills: Rust parses the container, MediaCodec decodes the AV1 item. */
    val AVIF_EXT = setOf("avif")

    /** Camera RAW containers, mirroring `RAW_EXT` in `vaultline-image`. */
    val RAW_EXT = setOf(
        "dng", "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "srw",
        "3fr", "erf", "kdc", "mrw", "x3f", "iiq",
    )

    /**
     * Image formats allowed a preview. Measured cold previews on the TV:
     * JPEG 100–450 ms, PNG ~200 ms, GIF 79 ms, WebP 211 ms, HEIC 289 ms,
     * RAW 328 ms, AVIF ~1–1.5 s through the AV1 decoder or the hidden
     * WebView. TIFF is absent because the decoder rejects the file.
     */
    val THUMB_IMAGE_EXT: Set<String> =
        JPEG_EXT + setOf("png", "gif", "webp", "bmp", "tif", "tiff") + PLATFORM_IMAGE_EXT + RAW_EXT

    /**
     * Video containers allowed a preview. H.264 262 ms and HEVC 341 ms through
     * the hardware decoder. AVI/MPG/MXF are read by [VideoFrame] when the
     * platform retriever returns nothing for them. A codec-level rejection
     * (AV1) is caught in [ThumbnailStore] and cached as "no preview" rather
     * than retried.
     */
    val THUMB_VIDEO_EXT = setOf(
        "mp4", "m4v", "mov", "mkv", "webm", "3gp", "3g2", "ts", "m2ts", "mts", "flv", "wmv",
        "avi", "mpg", "mpeg", "mxf",
    )

    fun extensionOf(path: String): String = path.substringAfterLast('.', "").lowercase()

    /** How a preview gets its pixels. `null` means this file gets no preview. */
    enum class ThumbRoute { Rust, Jpeg, PlatformImage, Video, Avif }

    /**
     * Preview route for one file, or null when it should show only its glyph.
     * Purely extension/class based — no I/O, safe to call during composition.
     */
    fun thumbnailRoute(path: String, cls: String): ThumbRoute? {
        val extension = extensionOf(path)
        return when {
            cls == "video" -> if (extension in THUMB_VIDEO_EXT) ThumbRoute.Video else null
            cls != "image" -> null
            extension in AVIF_EXT -> ThumbRoute.Avif
            extension in JPEG_EXT -> ThumbRoute.Jpeg
            extension in PLATFORM_IMAGE_EXT -> ThumbRoute.PlatformImage
            extension in THUMB_IMAGE_EXT -> ThumbRoute.Rust
            else -> null
        }
    }

    /** How a full-size image is decoded. */
    enum class DecodeRoute { Avif, PlatformImage, Raw, Jpeg, Packed }

    fun decodeRoute(path: String): DecodeRoute {
        val extension = extensionOf(path)
        return when {
            extension in AVIF_EXT -> DecodeRoute.Avif
            extension in PLATFORM_IMAGE_EXT -> DecodeRoute.PlatformImage
            extension in RAW_EXT -> DecodeRoute.Raw
            extension in JPEG_EXT -> DecodeRoute.Jpeg
            else -> DecodeRoute.Packed
        }
    }

    /** Header-only pixel size. Never decodes the image. */
    data class Bounds(val width: Int, val height: Int) {
        val megapixels: Long
            get() = if (width > 0 && height > 0) width.toLong() * height / 1_000_000L else 0L
    }

    fun boundsOf(path: String): Bounds {
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, options)
        return Bounds(options.outWidth, options.outHeight)
    }

    /**
     * The 8 MP rule. [platformJpeg] is the user setting: turning it off forces
     * the Rust decoder for every JPEG, including huge ones.
     */
    fun usePlatformJpeg(bounds: Bounds, platformJpeg: Boolean): Boolean =
        platformJpeg && bounds.megapixels >= PLATFORM_JPEG_MIN_MEGAPIXELS
}
