package dev.vaultline.tv.core

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.SystemClock
import android.util.Log
import dev.vaultline.core.NativeBridge

/**
 * QA hook: `am start --es benchimg <file>` decodes one image with both the Rust
 * decoder and the platform decoder and logs both timings. Used to decide which
 * path a big JPEG should take on this exact hardware instead of guessing.
 */
object ImageBench {
    fun run(path: String, token: String, maxDim: Int) {
        val rustStart = SystemClock.elapsedRealtime()
        val rust = runCatching { NativeBridge.decodeImage(path, maxDim) }
            .getOrNull()
            ?.let { bytes -> if (bytes.size >= 8) bytes.size else -1 }
        val rustMs = SystemClock.elapsedRealtime() - rustStart

        val platformStart = SystemClock.elapsedRealtime()
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, bounds)
        val longest = maxOf(bounds.outWidth, bounds.outHeight)
        var sample = 1
        while (longest / (sample * 2) >= maxDim) {
            sample *= 2
        }
        val bitmap: Bitmap? = runCatching {
            BitmapFactory.decodeFile(
                path,
                BitmapFactory.Options().apply {
                    inSampleSize = sample
                    inPreferredConfig = Bitmap.Config.ARGB_8888
                },
            )
        }.getOrNull()
        val platformMs = SystemClock.elapsedRealtime() - platformStart

        Log.i(
            "Vaultline",
            "benchimg token=$token path=$path rust=${rustMs}ms rustBytes=$rust " +
                "platform=${platformMs}ms sample=$sample " +
                "platformSize=${bitmap?.width}x${bitmap?.height} " +
                "sourceSize=${bounds.outWidth}x${bounds.outHeight}",
        )
        bitmap?.recycle()
    }
}
