package dev.vaultline.tv.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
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
import dev.vaultline.core.NativeBridge
import dev.vaultline.tv.data.FileRow
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Longest side handed to the Rust decoder. The panel is 1280×720, so 1280 is
 * all the detail the screen can show. It also matters for speed: JPEG DCT
 * scaling only offers 1, 1/2, 1/4 and 1/8, and asking for 1600 on a 5472-wide
 * photo forces the 1/2 step (5 MP decoded) instead of 1/4.
 */
private const val VIEWER_MAX_DIM = 1280

@Composable
fun ImageViewer(
    images: List<FileRow>,
    startIndex: Int,
    onClose: () -> Unit,
    token: String = "",
) {
    var index by remember { mutableIntStateOf(startIndex.coerceIn(0, images.lastIndex.coerceAtLeast(0))) }
    var bitmap by remember { mutableStateOf<Bitmap?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var loading by remember { mutableStateOf(true) }
    var zoom by remember { mutableFloatStateOf(1f) }
    var panX by remember { mutableFloatStateOf(0f) }
    var panY by remember { mutableFloatStateOf(0f) }
    var showInfo by remember { mutableStateOf(false) }
    val focusRequester = remember { FocusRequester() }
    val row = images.getOrNull(index)

    LaunchedEffect(index) {
        val target = images.getOrNull(index) ?: return@LaunchedEffect
        loading = true
        error = null
        bitmap = null
        zoom = 1f
        panX = 0f
        panY = 0f
        val started = android.os.SystemClock.elapsedRealtime()
        val result = withContext(Dispatchers.IO) {
            runCatching { decodePacked(target.path, VIEWER_MAX_DIM) }
                .recoverCatching { nativeFailure ->
                    // HEIC/HEIF (and AVIF on newer platforms) are not in the Rust
                    // decoder set, but the OS has had a hardware HEIF decoder
                    // since Android 9. Use it rather than refusing the file.
                    decodeOnPlatform(target.path, VIEWER_MAX_DIM)
                        ?: throw nativeFailure
                }
        }
        val elapsed = android.os.SystemClock.elapsedRealtime() - started
        result
            .onSuccess {
                bitmap = it
                android.util.Log.i(
                    "Vaultline",
                    "image token=$token path=${target.path} decoded=${it.width}x${it.height} ms=$elapsed",
                )
            }
            .onFailure {
                error = it.message ?: "This image could not be decoded."
                android.util.Log.w(
                    "Vaultline",
                    "image failed token=$token path=${target.path} ms=$elapsed why=${it.message}",
                )
            }
        loading = false
    }

    LaunchedEffect(Unit) { runCatching { focusRequester.requestFocus() } }

    fun step(delta: Int) {
        if (images.isEmpty()) return
        index = (index + delta).coerceIn(0, images.lastIndex)
    }

    BackHandler { onClose() }

    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black)
            .focusRequester(focusRequester)
            .focusable()
            .onKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onKeyEvent false
                when (event.key) {
                    Key.DirectionCenter, Key.Enter -> {
                        // OK toggles 1× / 2×; arrows pan while zoomed.
                        zoom = if (zoom > 1.01f) 1f else 2f
                        panX = 0f
                        panY = 0f
                        true
                    }
                    Key.DirectionLeft -> {
                        if (zoom > 1.01f) panX += 96f else step(-1)
                        true
                    }
                    Key.DirectionRight -> {
                        if (zoom > 1.01f) panX -= 96f else step(1)
                        true
                    }
                    Key.DirectionUp -> {
                        if (zoom > 1.01f) panY += 96f
                        true
                    }
                    Key.DirectionDown -> {
                        if (zoom > 1.01f) panY -= 96f
                        true
                    }
                    Key.ChannelUp -> {
                        step(-1)
                        true
                    }
                    Key.ChannelDown -> {
                        step(1)
                        true
                    }
                    Key.Menu -> {
                        showInfo = !showInfo
                        true
                    }
                    else -> false
                }
            },
    ) {
        bitmap?.let { image ->
            Image(
                bitmap = image.asImageBitmap(),
                contentDescription = row?.name,
                contentScale = ContentScale.Fit,
                modifier = Modifier
                    .fillMaxSize()
                    .padding(start = 40.dp, end = 40.dp, top = 62.dp, bottom = 52.dp)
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
                .padding(horizontal = 40.dp, vertical = 18.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicText(
                row?.name.orEmpty(),
                Modifier.weight(1f),
                style = VaultType.Body.copy(color = Vault.TextPrimary),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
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

        if (showInfo && bitmap != null) {
            val image = bitmap!!
            Column(
                Modifier
                    .align(Alignment.BottomStart)
                    .padding(start = 40.dp, bottom = 64.dp)
                    .background(Vault.Surface)
                    .padding(18.dp),
            ) {
                MicroLabel("IMAGE", color = Vault.Accent)
                Spacer(Modifier.height(10.dp))
                FactRow("DECODED", "${image.width} × ${image.height}")
                FactRow("SOURCE", row?.path.orEmpty())
                FactRow("ZOOM", if (zoom <= 1.01f) "Fit" else "${zoom}×")
            }
        }

        Row(
            Modifier
                .align(Alignment.BottomStart)
                .fillMaxWidth()
                .padding(horizontal = 40.dp, vertical = 20.dp),
            horizontalArrangement = Arrangement.spacedBy(22.dp),
        ) {
            MicroLabel("OK ZOOM")
            MicroLabel("← → BROWSE")
            MicroLabel("MENU DETAILS")
            MicroLabel("BACK CLOSE")
        }
    }
}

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
 * The Rust decoder returns [u32 LE width][u32 LE height][RGBA]. A zero width
 * means the rest of the buffer is a human-readable error message.
 */
/**
 * Platform decoder fallback, used only for formats the Rust core does not
 * implement (HEIC/HEIF, and AVIF where the OS supports it). Samples down while
 * decoding so a 12 MP HEIC does not allocate a full-size bitmap on a 1 GB TV.
 */
private fun decodeOnPlatform(path: String, maxDim: Int): Bitmap? {
    val extension = path.substringAfterLast('.', "").lowercase()
    if (extension !in setOf("heic", "heif", "avif")) return null

    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(path, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null

    var sample = 1
    while (bounds.outWidth / (sample * 2) >= maxDim && bounds.outHeight / (sample * 2) >= maxDim) {
        sample *= 2
    }
    val options = BitmapFactory.Options().apply {
        inSampleSize = sample
        inPreferredConfig = Bitmap.Config.ARGB_8888
    }
    return runCatching { BitmapFactory.decodeFile(path, options) }.getOrNull()
}

private fun decodePacked(path: String, maxDim: Int): Bitmap {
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
