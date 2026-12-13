package dev.vaultline.tv.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.os.SystemClock
import android.util.LruCache
import android.view.View
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import dev.vaultline.core.NativeBridge
import dev.vaultline.tv.core.ImageDecode
import dev.vaultline.tv.core.MediaFormats
import dev.vaultline.tv.core.WebPhoto
import dev.vaultline.tv.core.ThumbnailStore
import dev.vaultline.tv.data.FileRow
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Decoded-photo LRU shared by every viewer session: opening the same photo, or
 * stepping forward and back, does no work at all. 12 MB holds two 1280 px
 * frames — enough for Prev/Next stepping — and keeps the viewer's share of the
 * 90 MB PSS measured with a 96 MP photo open from growing further.
 */
private val photoCache = object : LruCache<String, Bitmap>(12 * 1024 * 1024) {
    override fun sizeOf(key: String, value: Bitmap): Int = value.byteCount
}

@Composable
fun ImageViewer(
    images: List<FileRow>,
    startIndex: Int,
    onClose: () -> Unit,
    token: String = "",
    maxDim: Int = 1280,
    platformJpeg: Boolean = true,
) {
    var index by remember { mutableIntStateOf(startIndex.coerceIn(0, images.lastIndex.coerceAtLeast(0))) }
    var bitmap by remember { mutableStateOf<Bitmap?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var loading by remember { mutableStateOf(true) }
    var zoom by remember { mutableFloatStateOf(1f) }
    var panX by remember { mutableFloatStateOf(0f) }
    var panY by remember { mutableFloatStateOf(0f) }
    var showInfo by remember { mutableStateOf(false) }
    var decodeMs by remember { mutableIntStateOf(0) }
    var barIndex by remember { mutableIntStateOf(0) }
    var barFocused by remember { mutableStateOf(false) }
    var surfaceSize by remember { mutableStateOf<Pair<Int, Int>?>(null) }
    val focusRequester = remember { FocusRequester() }
    val row = images.getOrNull(index)

    // AVIF is not decoded into a bitmap: the page's <img> is the decoder.
    val onPage = row != null && MediaFormats.isWebRoute(MediaFormats.decodeRoute(row.path))

    LaunchedEffect(index, maxDim, platformJpeg) {
        val target = images.getOrNull(index) ?: return@LaunchedEffect
        val key = "${target.path}@$maxDim@$platformJpeg"
        zoom = 1f
        panX = 0f
        panY = 0f
        error = null
        surfaceSize = null

        // Nothing is decoded here for AVIF: WebPhoto hands the file to a page
        // whose <img> is Chromium's own AVIF decoder. That is the whole gallery
        // this viewer came from, and it is both faster and free of the AV1
        // decoder's 1920x1088 ceiling.
        if (MediaFormats.isWebRoute(MediaFormats.decodeRoute(target.path))) {
            bitmap = null
            loading = true
            decodeMs = 0
            WebPhoto.show(target.path)
            return@LaunchedEffect
        }

        val cached = photoCache.get(key)
        if (cached != null) {
            bitmap = cached
            loading = false
            decodeMs = 0
            android.util.Log.i(
                "Vaultline",
                "image token=$token path=${target.path} decoded=${cached.width}x${cached.height} ms=0 cache=hit",
            )
            return@LaunchedEffect
        }

        loading = true
        bitmap = null
        val started = SystemClock.elapsedRealtime()
        // One pass on purpose. A cheap low-resolution first pass was measured
        // on the TV and made things worse: libjpeg only offers 1/1, 1/2, 1/4
        // and 1/8, so a 96 MP file pays the same entropy decode at 640 px as at
        // 1280 px and the photo then sharpens for a second time. The LRU above
        // is what makes browsing instant, not a second decode.
        val result = withContext(Dispatchers.IO) {
            runCatching { decodeAny(target.path, maxDim, platformJpeg) }
        }
        val elapsed = SystemClock.elapsedRealtime() - started
        loading = false
        decodeMs = elapsed.toInt()
        result
            .onSuccess { image ->
                bitmap = image
                photoCache.put(key, image)
                android.util.Log.i(
                    "Vaultline",
                    "image token=$token path=${target.path} " +
                        "decoded=${image.width}x${image.height} ms=$elapsed cache=miss",
                )
            }
            .onFailure { failure ->
                error = failure.message ?: "This image could not be decoded."
                android.util.Log.w(
                    "Vaultline",
                    "image failed token=$token path=${target.path} ms=$elapsed why=${failure.message}",
                )
            }
    }

    LaunchedEffect(Unit) { runCatching { focusRequester.requestFocus() } }

    // While a photo is open, the grid behind it must not keep decoding
    // previews: on a 1.2 GHz core that contention is what turned an 800 ms
    // photo into a 1.6 s one.
    DisposableEffect(Unit) {
        ThumbnailStore.enterInteractive()
        onDispose { ThumbnailStore.exitInteractive() }
    }

    DisposableEffect(Unit) {
        WebPhoto.listener = object : WebPhoto.Listener {
            override fun onLoaded(width: Int, height: Int, ms: Long) {
                loading = false
                decodeMs = ms.toInt()
                surfaceSize = width to height
            }

            override fun onFailed(message: String) {
                loading = false
                error = message
            }
        }
        onDispose {
            WebPhoto.listener = null
            WebPhoto.detach()
        }
    }

    LaunchedEffect(zoom, panX, panY, onPage) {
        if (onPage) WebPhoto.setTransform(zoom, panX, panY)
    }

    fun step(delta: Int) {
        if (images.isEmpty()) return
        index = (index + delta).coerceIn(0, images.lastIndex)
        barFocused = false
    }

    fun toggleZoom() {
        zoom = if (zoom > 1.01f) 1f else 2f
        panX = 0f
        panY = 0f
    }

    val barItems = listOf(
        BarItem("ZOOM", if (zoom > 1.01f) "2×" else "1×"),
        BarItem("DETAILS"),
        BarItem("PREV"),
        BarItem("NEXT"),
        BarItem("CLOSE"),
    )

    fun runBarAction(i: Int) {
        when (i) {
            0 -> toggleZoom()
            1 -> showInfo = !showInfo
            2 -> step(-1)
            3 -> step(1)
            4 -> onClose()
        }
    }

    BackHandler {
        if (barFocused) barFocused = false else onClose()
    }

    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black)
            .focusRequester(focusRequester)
            .focusable()
            .onKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onKeyEvent false
                val repeat = event.nativeKeyEvent.repeatCount > 0

                if (barFocused) {
                    return@onKeyEvent when (event.key) {
                        Key.DirectionLeft -> {
                            barIndex = (barIndex - 1).coerceAtLeast(0)
                            true
                        }
                        Key.DirectionRight -> {
                            barIndex = (barIndex + 1).coerceAtMost(barItems.lastIndex)
                            true
                        }
                        Key.DirectionUp -> {
                            barFocused = false
                            true
                        }
                        Key.DirectionCenter, Key.Enter -> {
                            if (!repeat) runBarAction(barIndex)
                            true
                        }
                        else -> false
                    }
                }

                when (event.key) {
                    Key.DirectionCenter, Key.Enter -> toggleZoom()
                    Key.DirectionLeft -> if (zoom > 1.01f) panX += 96f else step(-1)
                    Key.DirectionRight -> if (zoom > 1.01f) panX -= 96f else step(1)
                    // Not zoomed: DOWN is how the action bar is reached without a
                    // MENU key. Zoomed: DOWN pans, so the bar is reachable again
                    // once the photo is back at fit size.
                    Key.DirectionDown -> {
                        if (zoom > 1.01f) panY -= 96f else {
                            barFocused = true
                            barIndex = 0
                        }
                    }
                    Key.DirectionUp -> if (zoom > 1.01f) panY += 96f
                    Key.Menu -> {
                        barFocused = true
                        barIndex = 0
                    }
                    Key.ChannelUp -> step(-1)
                    Key.ChannelDown -> step(1)
                    else -> return@onKeyEvent false
                }
                true
            },
    ) {
        if (onPage) {
            AndroidView(
                factory = { context -> WebPhoto.view(context) ?: blackView(context) },
                modifier = Modifier
                    .fillMaxSize()
                    .padding(start = 40.dp, end = 40.dp, top = 58.dp, bottom = 92.dp),
                onRelease = { WebPhoto.detach() },
            )
        }

        bitmap?.let { image ->
            Image(
                bitmap = image.asImageBitmap(),
                contentDescription = row?.name,
                contentScale = ContentScale.Fit,
                modifier = Modifier
                    .fillMaxSize()
                    .padding(start = 40.dp, end = 40.dp, top = 58.dp, bottom = 92.dp)
                    .graphicsLayer(
                        scaleX = zoom,
                        scaleY = zoom,
                        translationX = panX,
                        translationY = panY,
                    ),
            )
        }

        Row(
            Modifier
                .align(Alignment.TopStart)
                .fillMaxWidth()
                .padding(horizontal = 40.dp, vertical = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicText(
                row?.name.orEmpty(),
                Modifier.weight(1f),
                style = VaultType.Body.copy(color = Vault.TextPrimary),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (decodeMs > 0) {
                BasicText(
                    "${decodeMs} ms",
                    style = VaultType.Mono.copy(color = Vault.TextMuted),
                )
                Spacer(Modifier.width(16.dp))
            }
            BasicText(
                "${index + 1} / ${images.size}",
                style = VaultType.Micro.copy(color = Vault.TextMuted, letterSpacing = 1.2.sp),
            )
        }

        if (loading) {
            BasicText(
                "Decoding…",
                Modifier.align(Alignment.Center),
                style = VaultType.Body.copy(color = Vault.TextSecondary),
            )
        }

        error?.let { message ->
            Column(
                Modifier.align(Alignment.Center).width(680.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                BasicText(
                    "Can't open this image",
                    style = VaultType.Title.copy(color = Vault.TextPrimary),
                )
                Spacer(Modifier.height(10.dp))
                BasicText(
                    message,
                    style = VaultType.Body.copy(color = Vault.TextSecondary),
                )
            }
        }

        val shown = bitmap?.let { image -> image.width to image.height } ?: surfaceSize
        if (showInfo && shown != null) {
            Column(
                Modifier
                    .align(Alignment.BottomStart)
                    .padding(start = 40.dp, bottom = 100.dp)
                    .background(Vault.Surface)
                    .padding(18.dp),
            ) {
                MicroLabel("IMAGE", color = Vault.Accent)
                Spacer(Modifier.height(10.dp))
                FactRow("DECODED", "${shown.first} × ${shown.second}")
                FactRow("ZOOM", if (zoom <= 1.01f) "Fit" else "${zoom.toInt()}×")
                FactRow("PATH", row?.path.orEmpty())
            }
        }

        Column(
            Modifier
                .align(Alignment.BottomStart)
                .fillMaxWidth()
                .padding(horizontal = 40.dp, vertical = 12.dp),
        ) {
            if (!barFocused) {
                Row(horizontalArrangement = Arrangement.spacedBy(22.dp)) {
                    MicroLabel("OK ZOOM")
                    MicroLabel("← → BROWSE")
                    MicroLabel("▼ ACTIONS")
                    MicroLabel("BACK CLOSE")
                }
                Spacer(Modifier.height(6.dp))
            }
            ActionBar(
                items = barItems,
                index = barIndex,
                focused = barFocused,
                onTap = { tapped ->
                    barIndex = tapped
                    barFocused = true
                    runBarAction(tapped)
                },
            )
        }
    }
}

/** Stand-in when this TV has no WebView, so the compose tree still renders. */
private fun blackView(context: android.content.Context): View =
    View(context).apply { setBackgroundColor(android.graphics.Color.BLACK) }

@Composable
private fun FactRow(label: String, value: String) {
    Row(Modifier.padding(vertical = 3.dp), verticalAlignment = Alignment.CenterVertically) {
        BasicText(
            label,
            Modifier.width(96.dp),
            style = VaultType.Micro.copy(color = Vault.TextMuted, letterSpacing = 1.2.sp),
        )
        BasicText(
            value,
            style = VaultType.Meta.copy(color = Vault.TextPrimary),
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/**
 * Format routing lives in [MediaFormats], the same table the grid previews
 * use. Big JPEGs are decoded by the platform on this SoC: Skia's JPEG path is
 * NEON-optimised libjpeg-turbo with scaled IDCT and the Rust crates are pure
 * scalar Rust, so above 8 MP the platform path is several times faster
 * (measured, see docs/MEDIA_MATRIX.md).
 */
private fun decodeAny(path: String, maxDim: Int, platformJpeg: Boolean): Bitmap {
    val route = MediaFormats.decodeRoute(path)
    return try {
        decodeByRoute(path, maxDim, platformJpeg)
    } catch (first: Throwable) {
        // Name and content can disagree (a PNG called .jpg, a file with no
        // extension). Packed already runs the sniffing chain; every other route
        // gets one more try through it before the error is shown.
        if (route == MediaFormats.DecodeRoute.Packed) throw first
        runCatching { ImageDecode.decodeBest(path, maxDim) }.getOrNull() ?: throw first
    }
}

private fun decodeByRoute(path: String, maxDim: Int, platformJpeg: Boolean): Bitmap {
    val extension = MediaFormats.extensionOf(path)
    return when (MediaFormats.decodeRoute(path)) {
        // AVIF never reaches this table any more: [ImageViewer] shows it on
        // WebPhoto's page, where Chromium decodes it for the screen.
        MediaFormats.DecodeRoute.Avif ->
            throw IllegalStateException("This AVIF has to be shown on the WebView page.")
        MediaFormats.DecodeRoute.Svg ->
            throw IllegalStateException("This SVG has to be shown on the WebView page.")
        MediaFormats.DecodeRoute.PlatformImage -> decodeOnPlatform(path, maxDim)
            ?: throw IllegalStateException(
                "This TV's ${extension.uppercase()} decoder rejected this file."
            )
        MediaFormats.DecodeRoute.Raw -> decodeRaw(path, maxDim)
        MediaFormats.DecodeRoute.Jpeg -> decodeJpeg(path, maxDim, platformJpeg)
        MediaFormats.DecodeRoute.Packed -> decodePacked(path, maxDim)
    }
}

/**
 * RAW files are shown from their embedded camera JPEG: Rust finds and extracts
 * it, the platform decoder renders it. Same picture a camera LCD shows, without
 * a demosaic pipeline that would need hundreds of MB.
 */
private fun decodeRaw(path: String, maxDim: Int): Bitmap {
    val packed = NativeBridge.rawPreview(path)
        ?: throw IllegalStateException("The RAW preview could not be read.")
    if (packed.size < 13) throw IllegalStateException("The RAW container returned no preview.")

    val header = ByteBuffer.wrap(packed, 0, 12).order(ByteOrder.LITTLE_ENDIAN)
    val width = header.int
    val height = header.int
    val orientation = header.int
    if (width <= 0 || height <= 0) throw IllegalStateException(String(packed, 12, packed.size - 12))

    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(packed, 12, packed.size - 12, bounds)
    val sample = sampleSizeFor(bounds.outWidth, bounds.outHeight, maxDim)
    val bitmap = runCatching {
        BitmapFactory.decodeByteArray(
            packed,
            12,
            packed.size - 12,
            BitmapFactory.Options().apply {
                inSampleSize = sample
                inPreferredConfig = Bitmap.Config.ARGB_8888
            },
        )
    }.getOrNull() ?: return decodePacked(path, maxDim)
    return orient(bitmap, orientation, maxDim)
}

private fun decodeJpeg(path: String, maxDim: Int, platformJpeg: Boolean): Bitmap {
    val bounds = MediaFormats.boundsOf(path)
    if (MediaFormats.usePlatformJpeg(bounds, platformJpeg)) {
        decodeJpegOnPlatform(path, maxDim, bounds)?.let { return it }
    }
    return decodePacked(path, maxDim)
}

/**
 * Platform decoder fallback. Samples down while decoding so a 12 MP HEIC does
 * not allocate a full-size bitmap on a 1 GB TV.
 */
private fun decodeOnPlatform(path: String, maxDim: Int): Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(path, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null

    val sample = sampleSizeFor(bounds.outWidth, bounds.outHeight, maxDim)
    val options = BitmapFactory.Options().apply {
        inSampleSize = sample
        inPreferredConfig = Bitmap.Config.ARGB_8888
    }
    return runCatching { BitmapFactory.decodeFile(path, options) }.getOrNull()
}

private fun decodeJpegOnPlatform(
    path: String,
    maxDim: Int,
    bounds: MediaFormats.Bounds,
): Bitmap? {
    if (bounds.width <= 0 || bounds.height <= 0) return null
    val sample = sampleSizeFor(bounds.width, bounds.height, maxDim)
    val bitmap = runCatching {
        BitmapFactory.decodeFile(
            path,
            BitmapFactory.Options().apply {
                inSampleSize = sample
                inPreferredConfig = Bitmap.Config.ARGB_8888
            },
        )
    }.getOrNull() ?: return null
    // BitmapFactory ignores EXIF; Rust reads the orientation without decoding.
    return orient(bitmap, NativeBridge.imageOrientation(path), maxDim)
}

/**
 * Largest power-of-two subsample that still covers [maxDim] on the long edge.
 * Android requires both edges to stay >= the requested size, but the panel only
 * constrains the long edge, and sampling more keeps a 96 MP JPEG off the heap.
 */
private fun sampleSizeFor(width: Int, height: Int, maxDim: Int): Int {
    if (width <= 0 || height <= 0) return 1
    val longest = maxOf(width, height)
    var sample = 1
    while (longest / (sample * 2) >= maxDim) {
        sample *= 2
    }
    return sample
}

private fun orient(source: Bitmap, orientation: Int, maxDim: Int): Bitmap {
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
    val longest = maxOf(source.width, source.height)
    val scale = if (longest > maxDim) maxDim.toFloat() / longest else 1f
    matrix.postScale(scale, scale)
    if (matrix.isIdentity) return source

    val result = Bitmap.createBitmap(source, 0, 0, source.width, source.height, matrix, true)
    if (result !== source) source.recycle()
    return result
}

/** Rust-or-platform chain for everything that is not JPEG, RAW, AVIF or SVG. */
private fun decodePacked(path: String, maxDim: Int): Bitmap = ImageDecode.decodeBest(path, maxDim)
