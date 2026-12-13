package dev.vaultline.tv.core

import android.graphics.Bitmap
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import dev.vaultline.core.NativeBridge
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * Still-image decoding for every format that is not JPEG-by-extension, AVIF,
 * SVG or RAW (those keep their own routes in [MediaFormats]).
 *
 * Two decoders, one order:
 *  * **Platform** ([decodePlatform]): `ImageDecoder`, which is Skia's NEON
 *    codecs. It decodes *at the target size* (sampling inside the codec), applies
 *    EXIF orientation itself and has no megapixel ceiling, so a 60 MP PNG or
 *    WebP opens instead of being refused. It reads PNG, GIF, WebP, BMP, ICO,
 *    WBMP, and HEIF where the device has the codec.
 *  * **Rust** ([decodeRust]): TIFF, TGA, PNM, DDS, HDR, EXR, QOI, farbfeld,
 *    JPEG XL, JPEG 2000. Whole-decode formats are capped there (24 MP; JPEG XL
 *    8 MP) with a typed message.
 *
 * Large Skia-readable files (>= [MediaFormats.PLATFORM_STILL_MIN_MEGAPIXELS])
 * go to the platform first; small ones keep the measured Rust path. Whichever
 * goes first, the other is the fallback, and if both fail the *Rust* message is
 * shown because it names the cause in plain words.
 *
 * A name that lies (a PNG called .jpg, no extension) is handled by asking Rust
 * what the bytes are after the first attempt failed, so the happy path pays for
 * no extra read.
 */
object ImageDecode {

    /** Skia-readable kinds as reported by `NativeBridge.sniffImage`. */
    private val PLATFORM_KINDS = setOf("jpeg", "png", "gif", "webp", "bmp", "ico", "heif")

    fun decodeBest(path: String, maxDim: Int): Bitmap {
        val extension = MediaFormats.extensionOf(path)
        val skia = MediaFormats.isSkiaStill(extension)

        if (skia && MediaFormats.usePlatformStill(MediaFormats.boundsOf(path))) {
            runCatching { decodePlatform(path, maxDim) }.getOrNull()?.let { return it }
        }

        val rust = runCatching { decodeRust(path, maxDim) }
        rust.getOrNull()?.let { return it }

        // Second chance: the bytes may be something else than the name says.
        val kind = NativeBridge.sniffImage(path)
        if (kind in PLATFORM_KINDS || skia) {
            runCatching { decodePlatform(path, maxDim) }.getOrNull()?.let { return it }
        }
        throw rust.exceptionOrNull() ?: IllegalStateException("This image could not be decoded.")
    }

    /** Platform decode at (about) [maxDim] on the long edge, orientation applied. */
    fun decodePlatform(path: String, maxDim: Int): Bitmap {
        val source = ImageDecoder.createSource(File(path))
        return ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            // Plain 8-bit sRGB: wide-gamut files would otherwise decode to a
            // 16-bit half-float bitmap, twice the RAM for nothing on this panel.
            decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
            val width = info.size.width
            val height = info.size.height
            val longest = max(width, height)
            if (longest > maxDim && maxDim > 0) {
                val scale = maxDim.toFloat() / longest
                decoder.setTargetSize(
                    max(1, (width * scale).roundToInt()),
                    max(1, (height * scale).roundToInt()),
                )
            }
            // A truncated download still shows what arrived.
            decoder.setOnPartialImageListener(ImageDecoder.OnPartialImageListener { true })
        }
    }

    /** Rust decode: packed `[w][h][RGBA]`, or `[0][0][message]`. */
    fun decodeRust(path: String, maxDim: Int): Bitmap {
        val bytes = NativeBridge.decodeImage(path, maxDim)
            ?: throw IllegalStateException("The native decoder did not answer.")
        if (bytes.size < 8) throw IllegalStateException("The native decoder returned no data.")

        val header = ByteBuffer.wrap(bytes, 0, 8).order(ByteOrder.LITTLE_ENDIAN)
        val width = header.int
        val height = header.int
        if (width <= 0 || height <= 0) {
            throw IllegalStateException(String(bytes, 8, bytes.size - 8))
        }
        val expected = width * height * 4
        if (bytes.size < 8 + expected) throw IllegalStateException("The image data was truncated.")

        val pixels = ByteBuffer.wrap(bytes, 8, expected).slice()
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        bitmap.copyPixelsFromBuffer(pixels)
        return bitmap
    }
}
