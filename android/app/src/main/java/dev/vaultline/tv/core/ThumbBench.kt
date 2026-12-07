package dev.vaultline.tv.core

import android.os.SystemClock
import android.util.Log
import dev.vaultline.core.NativeBridge
import java.io.File

/**
 * QA-only timing harness for the thumbnail pipeline, driven by
 * `am start --es thumbs <dir>`.
 *
 * It runs the exact production path twice: one cold pass (produce + encode +
 * write) and one warm pass (memory hits). The log lines are what proves the
 * "preview appears in well under a second" claim on the actual panel instead of
 * on a workstation.
 */
object ThumbBench {
    suspend fun run(directory: String, token: String, limit: Int = 12) {
        val folder = File(directory)
        val files = folder.listFiles()
            ?.filter { it.isFile && !it.name.startsWith(".") }
            ?.sortedBy { it.name }
            ?.take(limit)
            ?: run {
                Log.w("Vaultline", "thumb token=$token no files in $directory")
                return
            }

        val began = SystemClock.elapsedRealtime()
        var produced = 0
        for (pass in 1..2) {
            for (file in files) {
                val cls = runCatching { NativeBridge.classOf(file.name) }.getOrDefault("other")
                if (cls != "image" && cls != "video") continue
                val started = SystemClock.elapsedRealtime()
                val bitmap = ThumbnailStore.load(file.path, cls, THUMB_BENCH_WIDTH, 76)
                val ms = SystemClock.elapsedRealtime() - started
                if (pass == 1) produced += 1
                Log.i(
                    "Vaultline",
                    "thumb token=$token pass=$pass name=${file.name} cls=$cls ms=$ms " +
                        "size=${bitmap?.width}x${bitmap?.height} source=${ThumbnailStore.lastSource} " +
                        "disk=${ThumbnailStore.diskBytes()}B",
                )
            }
        }
        Log.i(
            "Vaultline",
            "thumb done token=$token files=$produced passes=2 total=${SystemClock.elapsedRealtime() - began}ms",
        )
    }

    private const val THUMB_BENCH_WIDTH = 320
}
