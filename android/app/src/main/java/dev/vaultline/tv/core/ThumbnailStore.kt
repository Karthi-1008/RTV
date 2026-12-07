package dev.vaultline.tv.core

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.MediaMetadataRetriever
import android.os.SystemClock
import android.util.Log
import android.util.LruCache
import dev.vaultline.core.NativeBridge
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.delay
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

/**
 * Preview thumbnails for the grid and the list.
 *
 * Three layers, cheapest first:
 *  1. **Memory** — an LRU of decoded bitmaps, so scrolling back is instant.
 *  2. **Disk** — one small JPEG per file, under `cacheDir/thumbs`. The bytes are
 *     produced by the Rust encoder, so a warm start never decodes a photo.
 *  3. **Produce** — Rust decodes + scales + encodes in a single JNI call for
 *     every format it owns. Video frames are the one case the platform has to
 *     hand over pixels (its hardware decoder is the only video decoder on this
 *     TV); those pixels are still encoded to JPEG by Rust so the cache stays
 *     uniform.
 *
 * Concurrency is capped at two: on a 1.2 GHz ARMv7 core more workers just make
 * the visible cells finish later. Compose cancels the coroutine when a cell
 * scrolls away, which is what keeps a fast flick through a folder cheap.
 */
object ThumbnailStore {
    private const val MEMORY_BYTES = 14 * 1024 * 1024
    private const val DISK_LIMIT_BYTES = 192L * 1024 * 1024
    private const val MIN_CACHE_ENTRY_BYTES = 512L
    private const val INTERACTIVE_WAIT_MS = 8_000

    /** Mirrors the viewer's rule: the platform JPEG path wins above 8 MP. */
    private const val PLATFORM_JPEG_MIN_MEGAPIXELS = 8L

    private val JPEG_EXT = setOf("jpg", "jpeg", "jpe")

    private val memory = object : LruCache<String, Bitmap>(MEMORY_BYTES) {
        override fun sizeOf(key: String, value: Bitmap): Int = value.byteCount
    }
    private val gate = Semaphore(2)

    @Volatile
    private var dir: File? = null

    /** Duration of the last non-cached thumbnail, for the QA bench log. */
    @Volatile
    var lastMs: Long = 0L
        private set

    /** `memory`, `disk`, `rust`, `platform` or `none` — where the last hit came from. */
    @Volatile
    var lastSource: String = "none"
        private set

    /** Set by whichever producer actually ran for the current request. */
    @Volatile
    private var producedSource: String = "rust"

    /**
     * >0 while a photo or video is open full screen. Grid previews then wait
     * instead of competing for the CPU with the thing the user is looking at.
     */
    private val interactive = AtomicInteger(0)

    fun enterInteractive() {
        interactive.incrementAndGet()
    }

    fun exitInteractive() {
        interactive.updateAndGet { if (it > 0) it - 1 else 0 }
    }

    fun init(context: Context) {
        if (dir != null) return
        val target = File(context.cacheDir, "thumbs")
        runCatching { target.mkdirs() }
        dir = target
        Thread({ trimDisk(target) }, "vaultline-thumbs-trim").apply {
            isDaemon = true
            start()
        }
    }

    /** Synchronous memory hit; safe to call from composition. */
    fun cached(path: String): Bitmap? = memory.get(cacheKey(path))

    suspend fun load(path: String, cls: String, width: Int, quality: Int): Bitmap? {
        val key = cacheKey(path)
        memory.get(key)?.let {
            lastSource = "memory"
            lastMs = 0
            return it
        }

        // Bounded wait: a stuck viewer must never freeze the grid for good.
        var waited = 0
        while (interactive.get() > 0 && waited < INTERACTIVE_WAIT_MS) {
            delay(80)
            waited += 80
        }

        val folder = dir
        val cachedFile = folder?.let { File(it, "$key.jpg") }
        if (cachedFile != null && cachedFile.length() > MIN_CACHE_ENTRY_BYTES) {
            val bytes = withContext(Dispatchers.IO) { runCatching { cachedFile.readBytes() }.getOrNull() }
            if (bytes != null) {
                decodeJpeg(bytes)?.let { bitmap ->
                    memory.put(key, bitmap)
                    lastSource = "disk"
                    lastMs = 0
                    return bitmap
                }
            }
        }

        return gate.withPermit {
            // Another cell may have finished the same file while we queued.
            memory.get(key)?.let {
                lastSource = "memory"
                lastMs = 0
                return@withPermit it
            }
            val started = SystemClock.elapsedRealtime()
            val packed = withContext(Dispatchers.IO) { produce(path, cls, width, quality) }
            val elapsed = SystemClock.elapsedRealtime() - started
            if (packed == null) {
                lastMs = elapsed
                lastSource = "none"
                return@withPermit null
            }
            val jpeg = jpegOf(packed) ?: return@withPermit null
            if (folder != null) {
                withContext(Dispatchers.IO) { writeAtomically(folder, key, jpeg) }
            }
            val bitmap = decodeJpeg(jpeg)
            if (bitmap != null) memory.put(key, bitmap)
            lastMs = elapsed
            lastSource = producedSource
            return@withPermit bitmap
        }
    }

    /** Frees both layers; returns the disk bytes that were removed. */
    suspend fun clear(): Long {
        memory.evictAll()
        val folder = dir ?: return 0L
        return withContext(Dispatchers.IO) {
            var freed = 0L
            folder.listFiles()?.forEach { file ->
                freed += file.length()
                runCatching { file.delete() }
            }
            freed
        }
    }

    fun diskBytes(): Long {
        val folder = dir ?: return 0L
        return folder.listFiles()?.sumOf { it.length() } ?: 0L
    }

    fun diskCount(): Int {
        val folder = dir ?: return 0
        return folder.listFiles()?.size ?: 0
    }

    // --- production -----------------------------------------------------------

    private fun produce(path: String, cls: String, width: Int, quality: Int): ByteArray? {
        val extension = path.substringAfterLast('.', "").lowercase()
        return try {
            when {
                cls == "video" -> videoFrame(path, width, quality)
                extension == "avif" -> {
                    producedSource = "platform"
                    AvifStill.decode(path, width)?.let { still ->
                        bitmapToJpeg(still, quality).also { still.recycle() }
                    }
                }
                extension == "heic" || extension == "heif" -> platformImage(path, width, quality)
                extension in JPEG_EXT -> jpegThumb(path, width, quality)
                else -> {
                    producedSource = "rust"
                    NativeBridge.thumbnailImage(path, width, quality)
                }
            }
        } catch (t: Throwable) {
            Log.w("Vaultline", "thumb failed path=$path why=${t.message}")
            null
        }
    }

    /**
     * JPEG preview. Rust owns the decode for ordinary photos, but a 96 MP file
     * costs ~2 s even at preview size through the scalar decoder: libjpeg still
     * has to entropy-decode the whole stream. Above 8 MP the platform's NEON
     * decoder with a DCT scale is used instead (measured 3–4× faster on this
     * SoC), and the resulting pixels are still encoded to JPEG by Rust.
     */
    private fun jpegThumb(path: String, width: Int, quality: Int): ByteArray? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, bounds)
        val megapixels = if (bounds.outWidth > 0) {
            bounds.outWidth.toLong() * bounds.outHeight / 1_000_000L
        } else {
            0L
        }
        if (megapixels < PLATFORM_JPEG_MIN_MEGAPIXELS) {
            producedSource = "rust"
            return NativeBridge.thumbnailImage(path, width, quality)
        }
        return platformImage(path, width, quality)?.also { producedSource = "platform" }
            ?: run {
                producedSource = "rust"
                NativeBridge.thumbnailImage(path, width, quality)
            }
    }

    /**
     * The one step Rust cannot own on this TV: a video frame needs the hardware
     * decoder. `getScaledFrameAtTime` asks the decoder for a frame already at
     * preview size, which is far cheaper than decoding 1080p and downscaling.
     */
    private fun videoFrame(path: String, width: Int, quality: Int): ByteArray? {
        val retriever = MediaMetadataRetriever()
        producedSource = "platform"
        return try {
            retriever.setDataSource(path)
            val durationMs = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)
                ?.toLongOrNull() ?: 0L
            val sourceWidth = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)
                ?.toIntOrNull() ?: 0
            val sourceHeight = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)
                ?.toIntOrNull() ?: 0
            val rotation = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION)
                ?.toIntOrNull() ?: 0

            // Just past the start: a keyframe there is nearly free to fetch,
            // while a 10% seek made the software AV1 decoder take 1.4 s.
            val atMicros = (durationMs / 100).coerceIn(0L, 2_000L) * 1000L
            val rotated = rotation % 180 != 0
            val displayWidth = if (rotated) sourceHeight else sourceWidth
            val displayHeight = if (rotated) sourceWidth else sourceHeight
            val targetWidth = width.coerceAtLeast(64)
            val targetHeight = if (displayWidth > 0 && displayHeight > 0) {
                ((targetWidth.toLong() * displayHeight) / displayWidth).toInt().coerceIn(32, 2048)
            } else {
                targetWidth * 9 / 16
            }

            val frame = retriever.getScaledFrameAtTime(
                atMicros,
                MediaMetadataRetriever.OPTION_CLOSEST_SYNC,
                targetWidth,
                targetHeight,
            ) ?: retriever.getFrameAtTime(atMicros, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)
                // AVI/MPEG-4 ASP: this extractor can fail to seek at all, but
                // the very first frame is still readable on most such files.
                ?: retriever.getFrameAtTime(0L, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)
                ?: return null

            val straight = if (rotation == 0) {
                frame
            } else {
                val matrix = Matrix().apply { postRotate(rotation.toFloat()) }
                Bitmap.createBitmap(frame, 0, 0, frame.width, frame.height, matrix, true)
                    .also { if (it !== frame) frame.recycle() }
            }
            bitmapToJpeg(straight, quality).also {
                if (straight !== frame) straight.recycle() else frame.recycle()
            }
        } catch (t: Throwable) {
            Log.w("Vaultline", "video thumb failed path=$path why=${t.message}")
            null
        } finally {
            runCatching { retriever.release() }
        }
    }

    /** Platform decoder for pixels (HEIC, huge JPEG), Rust encoder for the bytes. */
    private fun platformImage(path: String, width: Int, quality: Int): ByteArray? {
        producedSource = "platform"
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, bounds)
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        var sample = 1
        val longest = maxOf(bounds.outWidth, bounds.outHeight)
        while (longest / (sample * 2) >= width) sample *= 2
        val bitmap = BitmapFactory.decodeFile(
            path,
            BitmapFactory.Options().apply {
                inSampleSize = sample
                inPreferredConfig = Bitmap.Config.ARGB_8888
            },
        ) ?: return null
        // BitmapFactory ignores EXIF, so portrait photos would land sideways.
        val orientation = NativeBridge.imageOrientation(path)
        val upright = if (orientation == 1) bitmap else rotate(bitmap, orientation)
        return bitmapToJpeg(upright, quality).also {
            if (upright !== bitmap) bitmap.recycle()
            upright.recycle()
        }
    }

    private fun rotate(source: Bitmap, orientation: Int): Bitmap {
        val matrix = Matrix()
        when (orientation) {
            2 -> matrix.setScale(-1f, 1f)
            3 -> matrix.setRotate(180f)
            4 -> matrix.setScale(1f, -1f)
            5 -> {
                matrix.setRotate(90f)
                matrix.postScale(-1f, 1f)
            }
            6 -> matrix.setRotate(90f)
            7 -> {
                matrix.setRotate(-90f)
                matrix.postScale(-1f, 1f)
            }
            8 -> matrix.setRotate(-90f)
        }
        if (matrix.isIdentity) return source
        return runCatching {
            Bitmap.createBitmap(source, 0, 0, source.width, source.height, matrix, true)
        }.getOrDefault(source)
    }

    private fun bitmapToJpeg(bitmap: Bitmap, quality: Int): ByteArray? {
        val width = bitmap.width
        val height = bitmap.height
        if (width <= 0 || height <= 0) return null
        return try {
            val pixels = IntArray(width * height)
            bitmap.getPixels(pixels, 0, width, 0, 0, width, height)
            NativeBridge.encodeJpeg(width, height, pixels, quality)
        } catch (t: Throwable) {
            Log.w("Vaultline", "jpeg encode failed: ${t.message}")
            null
        }
    }

    // --- cache helpers --------------------------------------------------------

    /** `[u32 w][u32 h][jpeg]` → jpeg, or null when the payload is an error. */
    private fun jpegOf(packed: ByteArray): ByteArray? {
        if (packed.size < 9) return null
        val width = (packed[0].toInt() and 0xFF) or
            ((packed[1].toInt() and 0xFF) shl 8) or
            ((packed[2].toInt() and 0xFF) shl 16) or
            ((packed[3].toInt() and 0xFF) shl 24)
        if (width <= 0) {
            Log.w(
                "Vaultline",
                "thumb error: ${String(packed, 8, packed.size - 8)}",
            )
            return null
        }
        return packed.copyOfRange(8, packed.size)
    }

    private fun decodeJpeg(bytes: ByteArray): Bitmap? = runCatching {
        BitmapFactory.decodeByteArray(
            bytes,
            0,
            bytes.size,
            BitmapFactory.Options().apply { inPreferredConfig = Bitmap.Config.ARGB_8888 },
        )
    }.getOrNull()

    private fun writeAtomically(folder: File, key: String, jpeg: ByteArray) {
        runCatching {
            val temp = File(folder, "$key.tmp")
            temp.writeBytes(jpeg)
            if (!temp.renameTo(File(folder, "$key.jpg"))) temp.delete()
        }
    }

    private fun trimDisk(folder: File) {
        val files = folder.listFiles()?.filter { it.isFile } ?: return
        var total = files.sumOf { it.length() }
        if (total <= DISK_LIMIT_BYTES) return
        files.sortedBy { it.lastModified() }.forEach { file ->
            if (total <= DISK_LIMIT_BYTES) return
            total -= file.length()
            runCatching { file.delete() }
        }
    }

    /** Path + size + mtime: a re-encoded photo gets a new entry, not a stale one. */
    private fun cacheKey(path: String): String {
        val file = File(path)
        val stamp = "${file.length()}:${file.lastModified()}"
        val digest = MessageDigest.getInstance("SHA-1").digest("$path|$stamp".toByteArray())
        return digest.joinToString("") { "%02x".format(it) }.take(24)
    }
}
