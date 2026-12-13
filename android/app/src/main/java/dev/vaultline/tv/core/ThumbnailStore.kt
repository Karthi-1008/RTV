package dev.vaultline.tv.core

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.os.SystemClock
import android.util.Log
import android.util.LruCache
import dev.vaultline.core.NativeBridge
import java.io.File
import java.security.MessageDigest
import java.util.Collections
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.delay
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import kotlinx.coroutines.yield

/**
 * Preview thumbnails for the grid and the list.
 *
 * Three layers, cheapest first:
 *  1. **Memory** — an LRU of decoded bitmaps, so scrolling back is instant.
 *  2. **Disk** — one small JPEG per file, under `cacheDir/thumbs`. The bytes are
 *     produced by the Rust encoder, so a warm start never decodes a photo.
 *  3. **Produce** — [MediaFormats] decides the route. Rust decodes + scales +
 *     encodes in a single JNI call for every format it owns. Video frames are
 *     the one case the platform has to hand over pixels (its hardware decoder
 *     is the only video decoder on this TV); those pixels are still encoded to
 *     JPEG by Rust so the cache stays uniform.
 *
 * A file that produces no preview is remembered — in memory and as a zero-byte
 * `<key>.none` marker next to the JPEGs — so scrolling past a broken or
 * unsupported file never pays for it twice, even across restarts.
 *
 * Concurrency is capped at two: on a 1.2 GHz ARMv7 core more workers just make
 * the visible cells finish later. Compose cancels the coroutine when a cell
 * scrolls away, which is what keeps a fast flick through a folder cheap.
 */
object ThumbnailStore {
    /**
     * Measured on the TV: with 14 MB the PSS after scrolling a photo folder
     * reached 81 MB and the process had already started swapping. 10 MB still
     * holds ~33 previews (a 320 px thumbnail is ~300 KB), which is more than
     * a screenful in either layout.
     */
    private const val MEMORY_BYTES = 10 * 1024 * 1024
    private const val DISK_LIMIT_BYTES = 192L * 1024 * 1024
    private const val MIN_CACHE_ENTRY_BYTES = 512L
    private const val INTERACTIVE_WAIT_MS = 8_000

    /** Keys (path+size+mtime) known to have no usable preview on this TV. */
    private val failed: MutableSet<String> = Collections.newSetFromMap(ConcurrentHashMap())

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

    /** `memory`, `disk`, `rust`, `platform`, `avif` or `none` — where the last hit came from. */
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

    /**
     * >0 while a real request is being served. The warm pass backs off so a
     * tile the user is looking at always wins the CPU.
     */
    private val demands = AtomicInteger(0)

    /** Keys the warm pass already handled this session. */
    private val prefetched: MutableSet<String> =
        Collections.newSetFromMap(ConcurrentHashMap())

    /** Keys a coroutine is producing right now, so the same file is never decoded twice. */
    private val inFlight: MutableSet<String> =
        Collections.newSetFromMap(ConcurrentHashMap())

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
        Thread({
            trimDisk(target)
            // Load the "no preview" markers so a restart does not retry them.
            target.listFiles()
                ?.filter { it.name.endsWith(".none") }
                ?.forEach { failed.add(it.name.removeSuffix(".none")) }
        }, "vaultline-thumbs-trim").apply {
            isDaemon = true
            start()
        }
    }

    /** Synchronous memory hit; safe to call from composition. */
    fun cached(path: String): Bitmap? = memory.get(cacheKey(path))

    suspend fun load(path: String, cls: String, width: Int, quality: Int): Bitmap? =
        loadInternal(path, cls, width, quality, foreground = true)

    /**
     * Decodes previews for files the user has not reached yet, one at a time.
     *
     * A tile that is already in memory paints on its first frame, so scrolling
     * through a photo folder stays instant instead of showing a glyph per cell.
     * The first screen always wins the CPU: the pass starts after the visible
     * cells have had 1.5 s and backs off the moment a real request appears.
     */
    suspend fun prefetch(
        files: List<Pair<String, String>>,
        width: Int,
        quality: Int,
        limit: Int = 24,
    ) {
        if (files.isEmpty()) return
        delay(1_500)
        var warmed = 0
        for ((path, cls) in files) {
            if (warmed >= limit) return
            if (interactive.get() > 0) return
            if (MediaFormats.thumbnailRoute(path, cls) == null) continue
            val key = cacheKey(path)
            if (key in prefetched) continue
            if (memory.get(key) != null || failed.contains(key)) {
                prefetched.add(key)
                continue
            }
            val folder = dir
            if (folder != null && File(folder, "$key.jpg").length() > MIN_CACHE_ENTRY_BYTES) {
                prefetched.add(key)
                continue
            }
            // Something on screen is being decoded: leave it alone and try this
            // file again on the next pass.
            if (demands.get() > 0) {
                delay(400)
                if (demands.get() > 0) continue
            }
            prefetched.add(key)
            loadInternal(path, cls, width, quality, foreground = false)
            warmed += 1
            yield()
        }
    }

    private suspend fun loadInternal(
        path: String,
        cls: String,
        width: Int,
        quality: Int,
        foreground: Boolean,
    ): Bitmap? {
        if (foreground) demands.incrementAndGet()
        return try {
            loadBody(path, cls, width, quality)
        } finally {
            if (foreground) demands.decrementAndGet()
        }
    }

    private suspend fun loadBody(
        path: String,
        cls: String,
        width: Int,
        quality: Int,
    ): Bitmap? {
        // Formats with no preview route are answered without touching the CPU
        // and are not remembered: the route itself already says "no preview".
        if (MediaFormats.thumbnailRoute(path, cls) == null) {
            lastSource = "none"
            lastMs = 0
            return null
        }

        val key = cacheKey(path)
        if (failed.contains(key)) {
            lastSource = "none"
            lastMs = 0
            return null
        }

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

            // …or may still be decoding it right now. The grid and the warm
            // pass can ask for one file in the same moment, and on this TV a
            // 12 MP AVIF is 2–4 s: never pay for it twice.
            if (!claim(key)) {
                memory.get(key)?.let {
                    lastSource = "memory"
                    lastMs = 0
                    return@withPermit it
                }
                lastSource = "none"
                lastMs = 0
                return@withPermit null
            }

            try {
                val started = SystemClock.elapsedRealtime()
                val packed = withContext(Dispatchers.IO) { produce(path, cls, width, quality) }
                val elapsed = SystemClock.elapsedRealtime() - started
                val jpeg = packed?.let { jpegOf(it) }
                if (jpeg == null) {
                    // Remembered across visits and restarts: a file this decoder
                    // cannot render must not cost a second on every scroll past.
                    failed.add(key)
                    if (folder != null) {
                        withContext(Dispatchers.IO) { writeMarker(folder, key) }
                    }
                    lastMs = elapsed
                    lastSource = "none"
                    return@withPermit null
                }
                if (folder != null) {
                    withContext(Dispatchers.IO) { writeAtomically(folder, key, jpeg) }
                }
                val bitmap = decodeJpeg(jpeg)
                if (bitmap != null) memory.put(key, bitmap)
                lastMs = elapsed
                lastSource = producedSource
                return@withPermit bitmap
            } finally {
                inFlight.remove(key)
            }
        }
    }

    /**
     * Marks [key] as being produced, waiting for a coroutine that already has
     * it. False means "someone else did it": read the cache instead.
     */
    private suspend fun claim(key: String): Boolean {
        var waited = 0
        while (!inFlight.add(key)) {
            if (waited >= INTERACTIVE_WAIT_MS) return true
            delay(60)
            waited += 60
            if (memory.get(key) != null) return false
        }
        return true
    }

    /** Frees both layers; returns the disk bytes that were removed. */
    suspend fun clear(): Long {
        memory.evictAll()
        failed.clear()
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
        // "no preview" markers are zero-byte bookkeeping, not cached images.
        return folder.listFiles()?.count { it.name.endsWith(".jpg") } ?: 0
    }

    // --- production -----------------------------------------------------------

    private fun produce(path: String, cls: String, width: Int, quality: Int): ByteArray? {
        val route = MediaFormats.thumbnailRoute(path, cls) ?: return null
        return try {
            when (route) {
                MediaFormats.ThumbRoute.Video -> videoFrame(path, width, quality)
                MediaFormats.ThumbRoute.PlatformImage -> platformImage(path, width, quality)
                MediaFormats.ThumbRoute.Jpeg -> jpegThumb(path, width, quality)
                MediaFormats.ThumbRoute.Avif -> avifThumb(path, width, quality)
                MediaFormats.ThumbRoute.Svg -> svgThumb(path, width, quality)
                MediaFormats.ThumbRoute.Rust -> {
                    producedSource = "rust"
                    rustOrPlatformStill(path, width, quality)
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
        if (!MediaFormats.usePlatformJpeg(MediaFormats.boundsOf(path), true)) {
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
     * PNG/WebP/GIF/BMP/ICO and the Rust-only formats. Rust decodes whole images
     * and refuses anything over 24 MP, so big Skia-readable files (and any Rust
     * failure on one) use the platform's sampled decoder instead; the pixels are
     * still encoded to JPEG by Rust like every other cache entry.
     */
    private fun rustOrPlatformStill(path: String, width: Int, quality: Int): ByteArray? {
        val skia = MediaFormats.isSkiaStill(MediaFormats.extensionOf(path))
        if (skia && MediaFormats.usePlatformStill(MediaFormats.boundsOf(path))) {
            platformStillThumb(path, width, quality)?.let {
                producedSource = "platform"
                return it
            }
        }
        val rust = NativeBridge.thumbnailImage(path, width, quality)
        if (rust != null && jpegOf(rust) != null) return rust
        if (skia) {
            platformStillThumb(path, width, quality)?.let {
                producedSource = "platform"
                return it
            }
        }
        return rust
    }

    private fun platformStillThumb(path: String, width: Int, quality: Int): ByteArray? {
        val bitmap = runCatching { ImageDecode.decodePlatform(path, width) }.getOrNull() ?: return null
        return bitmapToJpeg(bitmap, quality).also { bitmap.recycle() }
    }

    /** SVG preview: Chromium draws it in the shared hidden WebView, Rust encodes it. */
    private fun svgThumb(path: String, width: Int, quality: Int): ByteArray? {
        producedSource = "svg"
        val bitmap = HiddenWebAvif.decode(path, width) ?: run {
            Log.i("Vaultline", "svg thumb none path=$path why=${HiddenWebAvif.lastError}")
            return null
        }
        return bitmapToJpeg(bitmap, quality).also { bitmap.recycle() }
    }

    /**
     * The one step Rust cannot own on this TV: a video frame needs the hardware
     * decoder. `getScaledFrameAtTime` asks the decoder for a frame already at
     * preview size, which is far cheaper than decoding 1080p and downscaling.
     */
    private fun videoFrame(path: String, width: Int, quality: Int): ByteArray? {
        // AV1 frames cost ~1.2 s each on this SoC's software decoder. The
        // container says nothing about the codec, but reading the track header
        // is cheap, so an AV1 file is refused a preview up front.
        if (isAv1(path)) {
            Log.i("Vaultline", "thumb skip av1 path=$path")
            return null
        }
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

            // A real 4K H.264 frame costs ~2.9 s even scaled to 320 px (the
            // decoder still runs at 4K), and this panel could not show the
            // detail anyway. Above 1080p there is no preview.
            if (maxOf(sourceWidth, sourceHeight) > 1920) {
                Log.i("Vaultline", "thumb skip >1080p path=$path ${sourceWidth}x$sourceHeight")
                return null
            }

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
                ?: return decoderFrame(path, width, quality)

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

    /**
     * AVIF preview. Android 11 has no still-image AVIF decoder, so the same two
     * paths the viewer uses produce the pixels: the TV's AV1 decoder (free for
     * files inside its 1920x1088 limit) and, past that limit, the hidden
     * WebView. The bitmap is then encoded to JPEG by Rust like every other
     * cache entry, so a warm grid never touches the WebView again.
     */
    private fun avifThumb(path: String, width: Int, quality: Int): ByteArray? {
        producedSource = "avif"
        val bitmap = AvifStill.decode(path, width, subsample = true)
            ?: HiddenWebAvif.decode(path, width)
            ?: run {
                Log.i(
                    "Vaultline",
                    "avif thumb none path=$path why=${AvifStill.lastError ?: HiddenWebAvif.lastError}",
                )
                return null
            }
        return bitmapToJpeg(bitmap, quality).also { bitmap.recycle() }
    }

    /**
     * Last resort for containers the retriever returns nothing for on this TV
     * (AVI, MPG, MXF). The codec decodes the first frame straight from the
     * track, and Rust encodes those pixels to JPEG like every other preview.
     */
    private fun decoderFrame(path: String, width: Int, quality: Int): ByteArray? {
        val bitmap = VideoFrame.decode(path, width) ?: return null
        producedSource = "platform"
        return bitmapToJpeg(bitmap, quality).also { bitmap.recycle() }
    }

    /** True when the first video track is AV1, read from the track header only. */
    private fun isAv1(path: String): Boolean {
        val extractor = MediaExtractor()
        return try {
            extractor.setDataSource(path)
            (0 until extractor.trackCount).any { index ->
                val mime = runCatching {
                    extractor.getTrackFormat(index).getString(MediaFormat.KEY_MIME)
                }.getOrNull()
                mime == MediaFormat.MIMETYPE_VIDEO_AV1
            }
        } catch (t: Throwable) {
            false
        } finally {
            runCatching { extractor.release() }
        }
    }

    /** Platform decoder for pixels (HEIC, huge JPEG), Rust encoder for the bytes. */
    private fun platformImage(path: String, width: Int, quality: Int): ByteArray? {
        producedSource = "platform"
        val bounds = MediaFormats.boundsOf(path)
        if (bounds.width <= 0 || bounds.height <= 0) return null
        var sample = 1
        val longest = maxOf(bounds.width, bounds.height)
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

    /** Zero-byte record that this key produced no preview. Survives restarts. */
    private fun writeMarker(folder: File, key: String) {
        runCatching { File(folder, "$key.none").writeBytes(ByteArray(0)) }
    }

    private fun writeAtomically(folder: File, key: String, jpeg: ByteArray) {
        runCatching {
            val temp = File(folder, "$key.tmp")
            temp.writeBytes(jpeg)
            if (!temp.renameTo(File(folder, "$key.jpg"))) temp.delete()
        }
    }

    private fun trimDisk(folder: File) {
        // Only JPEGs count against the cap; the zero-byte markers stay so a
        // trimmed cache does not turn into a retry of everything that failed.
        val files = folder.listFiles()?.filter { it.isFile && it.name.endsWith(".jpg") } ?: return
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
