package dev.vaultline.tv.core

import android.graphics.Bitmap
import android.media.Image
import java.nio.ByteBuffer

/**
 * YUV 4:2:0 (BT.601 limited range) → ARGB bitmap.
 *
 * Two decoders on this TV hand back `Image` objects instead of bitmaps: the AV1
 * still decoder and any video decoder reached through [VideoFrame]. Both need
 * the same conversion, and on a 1.2 GHz ARMv7 core the loop is the expensive
 * part, so it lives in one place.
 */
internal object Yuv420 {
    /**
     * Converts [image] and scales it to [maxDim] on the long edge.
     *
     * [subsample] is for grid previews: the frame is read on a grid a few pixels
     * apart with four taps per output pixel, which takes a 1080p still from
     * 2.1 M pixel conversions to ~0.23 M without visible aliasing at 320 px.
     */
    fun toBitmap(image: Image, maxDim: Int, subsample: Boolean): Bitmap? {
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

        val step = if (!subsample) 1 else
            (maxOf(width, height) / maxDim.coerceAtLeast(1)).coerceAtLeast(1)
        val outWidth = (width + step - 1) / step
        val outHeight = (height + step - 1) / step
        val pixels = IntArray(outWidth * outHeight)

        fun argbAt(sourceRow: Int, column: Int): Int {
            val yBase = sourceRow * y.rowStride + crop.left * y.pixelStride
            val uvSourceRow = sourceRow / 2
            val uvBase = uvSourceRow * u.rowStride + (crop.left / 2) * u.pixelStride
            val yValue = yBuffer.get(yBase + column * y.pixelStride).toInt() and 0xFF
            val uIndex = uvBase + (column / 2) * u.pixelStride
            val vIndex = uvBase + (column / 2) * v.pixelStride
            val uValue = (uBuffer.get(uIndex).toInt() and 0xFF) - 128
            val vValue = (vBuffer.get(vIndex).toInt() and 0xFF) - 128

            val c = (yValue - 16).coerceAtLeast(0)
            val r = (1.164f * c + 1.596f * vValue).toInt().coerceIn(0, 255)
            val g = (1.164f * c - 0.813f * vValue - 0.391f * uValue).toInt().coerceIn(0, 255)
            val b = (1.164f * c + 2.018f * uValue).toInt().coerceIn(0, 255)
            return (0xFF shl 24) or (r shl 16) or (g shl 8) or b
        }

        if (step == 1) {
            for (row in 0 until height) {
                val sourceRow = crop.top + row
                for (column in 0 until width) {
                    pixels[row * width + column] = argbAt(sourceRow, column)
                }
            }
        } else {
            val half = step / 2
            for (row in 0 until outHeight) {
                for (column in 0 until outWidth) {
                    var a = 0
                    var r = 0
                    var g = 0
                    var b = 0
                    for (ty in 0..1) {
                        val py = crop.top + (row * step + ty * half).coerceAtMost(height - 1)
                        for (tx in 0..1) {
                            val px = (column * step + tx * half).coerceAtMost(width - 1)
                            val pixel = argbAt(py, px)
                            a += pixel ushr 24
                            r += (pixel shr 16) and 0xFF
                            g += (pixel shr 8) and 0xFF
                            b += pixel and 0xFF
                        }
                    }
                    pixels[row * outWidth + column] =
                        ((a / 4) shl 24) or ((r / 4) shl 16) or ((g / 4) shl 8) or (b / 4)
                }
            }
        }

        val bitmap = Bitmap.createBitmap(pixels, outWidth, outHeight, Bitmap.Config.ARGB_8888)
        return if (outWidth > maxDim || outHeight > maxDim) {
            val factor = maxDim.toFloat() / maxOf(outWidth, outHeight).toFloat()
            val targetWidth = (outWidth * factor).toInt().coerceAtLeast(1)
            val targetHeight = (outHeight * factor).toInt().coerceAtLeast(1)
            Bitmap.createScaledBitmap(bitmap, targetWidth, targetHeight, true)
                .also { if (it !== bitmap) bitmap.recycle() }
        } else {
            bitmap
        }
    }
}
