package dev.vaultline.tv.core

import android.graphics.Bitmap
import android.media.Image
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.SystemClock
import dev.vaultline.core.NativeBridge
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * AVIF still images.
 *
 * Android 11 has no AVIF still-image decoder, and no pure-Rust AV1 decoder is
 * buildable for 32-bit ARM. But this TV ships `c2.android.av1.decoder`, so an
 * AVIF is decoded the same way an AV1 video frame is: Rust validates the
 * ISO-BMFF container and extracts the AV1 bitstream, this class feeds it to
 * MediaCodec and converts the YUV frame to a bitmap.
 */
object AvifStill {
    private const val TIMEOUT_US = 10_000L
    private const val BUDGET_MS = 20_000L

    /** Decodes an AVIF, or returns null with the reason in [lastError]. */
    fun decode(path: String, maxDim: Int): Bitmap? {
        lastError = null
        val packed = NativeBridge.avifStill(path)
        if (packed == null || packed.size < 13) {
            lastError = "The AVIF container could not be read."
            return null
        }

        val header = ByteBuffer.wrap(packed, 0, 12).order(ByteOrder.LITTLE_ENDIAN)
        val width = header.int
        val height = header.int
        val bitDepth = header.int
        if (width <= 0 || height <= 0) {
            lastError = String(packed, 12, packed.size - 12)
            return null
        }

        // Measured on this TV: both AV1 decoders stop at 1920x1088 (see their
        // <Limit name="size"> entries). A larger still cannot be decoded at all —
        // 1920x1080 takes 1.1 s, 2048x1536 is refused, 4000x6000 spends ~2 s and
        // then errors inside OMX.MS.AV1.Decoder. Refusing it up front keeps the
        // message specific and costs nothing.
        val limit = av1Limit
        if (width > limit.width || height > limit.height) {
            val name = path.substringAfterLast('/')
            lastError = "This AVIF is $width\u00d7$height. The TV's AV1 decoder handles at most " +
                "${limit.width}\u00d7${limit.height}, so this file cannot be decoded here. " +
                "Convert it on a computer: ffmpeg -i \"$name\" ${name.substringBeforeLast('.')}.jpg"
            return null
        }

        val obu = packed.copyOfRange(12, packed.size)
        return runCatching { decodeAv1(obu, width, height, bitDepth, maxDim) }
            // A MediaCodec exception often carries no message; without a fallback
            // the viewer would show the generic "could not be decoded" line.
            .onFailure { lastError = it.message ?: "The AV1 decoder rejected this AVIF (${it.javaClass.simpleName})." }
            .getOrNull()
    }

    /** Largest frame the first AV1 decoder on this device advertises. */
    private data class Limit(val width: Int, val height: Int)

    private val av1Limit: Limit by lazy {
        val fallback = Limit(1920, 1088)
        runCatching {
            MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
                .firstOrNull { info ->
                    !info.isEncoder &&
                        info.supportedTypes.any { it.equals(MediaFormat.MIMETYPE_VIDEO_AV1, true) }
                }
                ?.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AV1)
                ?.videoCapabilities
                ?.let { capabilities ->
                    val width = capabilities.supportedWidths.upper
                    val height = capabilities.supportedHeights.upper
                    if (width > 0 && height > 0) Limit(width, height) else fallback
                }
        }.getOrNull() ?: fallback
    }

    var lastError: String? = null
        private set

    private fun decodeAv1(
        obu: ByteArray,
        width: Int,
        height: Int,
        bitDepth: Int,
        maxDim: Int,
    ): Bitmap? {
        val codec = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AV1)
        try {
            val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AV1, width, height)
            format.setInteger(
                MediaFormat.KEY_COLOR_FORMAT,
                MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible,
            )
            format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, obu.size)
            codec.configure(format, null, null, 0)
            codec.start()

            val deadline = SystemClock.elapsedRealtime() + BUDGET_MS
            var queued = false
            val info = MediaCodec.BufferInfo()

            while (SystemClock.elapsedRealtime() < deadline) {
                if (!queued) {
                    val index = codec.dequeueInputBuffer(TIMEOUT_US)
                    if (index >= 0) {
                        val buffer = codec.getInputBuffer(index)
                        if (buffer == null || buffer.capacity() < obu.size) {
                            lastError = "The AVIF image is too large for the AV1 decoder."
                            return null
                        }
                        buffer.clear()
                        buffer.put(obu)
                        // An AVIF primary item is a complete AV1 temporal unit, so
                        // one buffer with end-of-stream is the whole stream.
                        codec.queueInputBuffer(
                            index,
                            0,
                            obu.size,
                            0,
                            MediaCodec.BUFFER_FLAG_END_OF_STREAM,
                        )
                        queued = true
                    }
                }

                when (val output = codec.dequeueOutputBuffer(info, TIMEOUT_US)) {
                    MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> Unit
                    MediaCodec.INFO_TRY_AGAIN_LATER -> Unit
                    else -> if (output >= 0) {
                        val bitmap = runCatching { codec.getOutputImage(output) }
                            .getOrNull()
                            ?.let { image -> yuvToBitmap(image, maxDim) }
                        codec.releaseOutputBuffer(output, false)
                        if (bitmap != null) return bitmap
                        lastError = "The AV1 decoder returned no frame (${bitDepth}-bit AVIF)."
                        return null
                    }
                }
            }
            lastError = "The AV1 decoder timed out on this ${bitDepth}-bit AVIF."
            return null
        } finally {
            runCatching { codec.stop() }
            codec.release()
        }
    }

    /** BT.601 limited-range YUV 4:2:0 → ARGB, then scaled to [maxDim]. */
    private fun yuvToBitmap(image: Image, maxDim: Int): Bitmap? {
        val crop = image.cropRect
        val width = crop.width()
        val height = crop.height()
        if (width <= 0 || height <= 0) return null

        val planes = image.planes
        if (planes.size < 3) return null
        val y = planes[0]
        val u = planes[1]
        val v = planes[2]
        val yBuffer: ByteBuffer = y.buffer
        val uBuffer: ByteBuffer = u.buffer
        val vBuffer: ByteBuffer = v.buffer

        val pixels = IntArray(width * height)
        for (row in 0 until height) {
            val sourceRow = crop.top + row
            val yBase = sourceRow * y.rowStride + crop.left * y.pixelStride
            val uvSourceRow = sourceRow / 2
            val uvBase = uvSourceRow * u.rowStride + (crop.left / 2) * u.pixelStride
            for (column in 0 until width) {
                val yValue = yBuffer.get(yBase + column * y.pixelStride).toInt() and 0xFF
                val uIndex = uvBase + (column / 2) * u.pixelStride
                val vIndex = uvBase + (column / 2) * v.pixelStride
                val uValue = (uBuffer.get(uIndex).toInt() and 0xFF) - 128
                val vValue = (vBuffer.get(vIndex).toInt() and 0xFF) - 128

                val c = (yValue - 16).coerceAtLeast(0)
                val r = (1.164f * c + 1.596f * vValue).toInt().coerceIn(0, 255)
                val g = (1.164f * c - 0.813f * vValue - 0.391f * uValue).toInt().coerceIn(0, 255)
                val b = (1.164f * c + 2.018f * uValue).toInt().coerceIn(0, 255)
                pixels[row * width + column] = (0xFF shl 24) or (r shl 16) or (g shl 8) or b
            }
        }

        val bitmap = Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888)
        return if (width > maxDim || height > maxDim) {
            val factor = maxDim.toFloat() / maxOf(width, height).toFloat()
            val targetWidth = (width * factor).toInt().coerceAtLeast(1)
            val targetHeight = (height * factor).toInt().coerceAtLeast(1)
            Bitmap.createScaledBitmap(bitmap, targetWidth, targetHeight, true)
                .also { if (it !== bitmap) bitmap.recycle() }
        } else {
            bitmap
        }
    }
}
