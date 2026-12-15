package dev.vaultline.tv.ui

import android.graphics.Bitmap
import android.graphics.Color as AndroidColor
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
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
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.vaultline.tv.data.FileRow
import java.io.File
import kotlin.math.min
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** Largest page bitmap we will allocate (pixels). A page at 1280 px wide is ~2.3 MP. */
private const val MAX_PAGE_PIXELS = 6_000_000

/** Pixels moved per UP/DOWN press in fit-width mode. */
private const val SCROLL_STEP = 140

private enum class Zoom { Fit, Width }

/** One open PDF. `PdfRenderer` allows a single open page at a time, so [lock] serialises use. */
private class PdfDoc(val pfd: ParcelFileDescriptor, val renderer: PdfRenderer) {
    val lock = Mutex()
    val pageCount: Int get() = renderer.pageCount

    fun close() {
        runCatching { renderer.close() }
        runCatching { pfd.close() }
    }
}

private class Rendered(val bitmap: Bitmap, val page: Int, val zoom: Zoom, val width: Int, val height: Int)

/**
 * PDF viewer on the platform's `PdfRenderer` (PDFium): pages are rendered one at a
 * time at the size they will be shown, so memory stays at one or two bitmaps no
 * matter how long the document is. Scanned PDFs work (they are just images).
 *
 * Keys: LEFT/RIGHT (or CH+/CH-) change page; OK switches between whole-page and
 * fit-width; in fit-width UP/DOWN scroll and run on into the next/previous page.
 * Text is not selectable here, and password-protected files are refused with a
 * message instead of being guessed at.
 */
@Composable
fun PdfViewer(file: FileRow, onClose: () -> Unit) {
    var doc by remember { mutableStateOf<PdfDoc?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var page by remember { mutableIntStateOf(0) }
    var zoom by remember { mutableStateOf(Zoom.Fit) }
    var scrollY by remember { mutableIntStateOf(0) }
    var area by remember { mutableStateOf(IntSize.Zero) }
    var shown by remember { mutableStateOf<Rendered?>(null) }
    var showInfo by remember { mutableStateOf(false) }
    var barFocused by remember { mutableStateOf(false) }
    var barIndex by remember { mutableIntStateOf(0) }
    val barItems = listOf(BarItem("INFO"), BarItem("CLOSE"))
    val focusRequester = remember { FocusRequester() }

    LaunchedEffect(file.path) {
        val result = withContext(Dispatchers.IO) {
            runCatching {
                val pfd = ParcelFileDescriptor.open(File(file.path), ParcelFileDescriptor.MODE_READ_ONLY)
                try {
                    PdfDoc(pfd, PdfRenderer(pfd))
                } catch (t: Throwable) {
                    runCatching { pfd.close() }
                    throw t
                }
            }
        }
        result
            .onSuccess { doc = it }
            .onFailure {
                error = when (it) {
                    is SecurityException -> "This PDF is password-protected, so it cannot be shown."
                    else -> "This PDF could not be opened. It may be damaged or use an unsupported feature."
                }
                android.util.Log.w("Vaultline", "pdf open failed path=${file.path} why=${it.message}")
            }
    }
    DisposableEffect(file.path) {
        onDispose {
            shown?.bitmap?.recycle()
            doc?.close()
        }
    }
    LaunchedEffect(Unit) { runCatching { focusRequester.requestFocus() } }
    BackHandler {
        when {
            showInfo -> showInfo = false
            barFocused -> barFocused = false
            else -> onClose()
        }
    }

    val current = doc
    LaunchedEffect(current, page, zoom, area) {
        if (current == null || area.width <= 0 || area.height <= 0) return@LaunchedEffect
        val started = android.os.SystemClock.elapsedRealtime()
        val rendered = runCatching {
            current.lock.withLock {
                withContext(Dispatchers.IO) { renderPage(current, page, area.width, area.height, zoom) }
            }
        }.onFailure {
            android.util.Log.w("Vaultline", "pdf render failed page=$page why=${it.message}")
        }.getOrNull() ?: return@LaunchedEffect
        shown = rendered // the previous bitmap is left to the GC: Compose may still be drawing it
        android.util.Log.i(
            "Vaultline",
            "pdf path=${file.path} page=${page + 1}/${current.pageCount} zoom=$zoom " +
                "bitmap=${rendered.width}x${rendered.height} ms=${android.os.SystemClock.elapsedRealtime() - started}",
        )
    }

    val pageCount = current?.pageCount ?: 0

    fun goPage(delta: Int, toBottom: Boolean = false) {
        val next = (page + delta).coerceIn(0, (pageCount - 1).coerceAtLeast(0))
        if (next != page) {
            page = next
            scrollY = if (toBottom) Int.MAX_VALUE else 0
        }
    }

    fun runBarAction(i: Int) {
        when (i) {
            0 -> showInfo = true
            1 -> onClose()
        }
    }

    Box(
        Modifier
            .fillMaxSize()
            .background(Vault.Bg)
            .focusRequester(focusRequester)
            .focusable()
            .onKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onKeyEvent false
                if (isInfoEvent(event)) {
                    showInfo = true
                    return@onKeyEvent true
                }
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
                            if (event.nativeKeyEvent.repeatCount == 0) runBarAction(barIndex)
                            true
                        }
                        else -> false
                    }
                }
                val bitmapHeight = shown?.takeIf { it.page == page }?.height ?: 0
                val maxScroll = (bitmapHeight - area.height).coerceAtLeast(0)
                when (event.key) {
                    Key.DirectionRight, Key.ChannelDown, Key.PageDown -> {
                        goPage(1)
                        true
                    }
                    Key.DirectionLeft, Key.ChannelUp, Key.PageUp -> {
                        goPage(-1)
                        true
                    }
                    Key.DirectionDown -> {
                        if (zoom == Zoom.Width && scrollY < maxScroll) {
                            scrollY = (scrollY + SCROLL_STEP).coerceAtMost(maxScroll)
                        } else if (page >= pageCount - 1) {
                            barFocused = true
                            barIndex = 0
                        } else {
                            goPage(1)
                        }
                        true
                    }
                    Key.DirectionUp -> {
                        if (zoom == Zoom.Width && scrollY > 0) {
                            scrollY = (scrollY - SCROLL_STEP).coerceAtLeast(0)
                        } else {
                            goPage(-1, toBottom = zoom == Zoom.Width)
                        }
                        true
                    }
                    Key.DirectionCenter, Key.Enter -> {
                        zoom = if (zoom == Zoom.Fit) Zoom.Width else Zoom.Fit
                        scrollY = 0
                        true
                    }
                    Key.Menu -> {
                        barFocused = true
                        barIndex = 0
                        true
                    }
                    else -> false
                }
            },
    ) {
        Column(Modifier.fillMaxSize()) {
            Box(
                Modifier.weight(1f).fillMaxWidth().onSizeChanged { area = it },
                contentAlignment = Alignment.Center,
            ) {
                val rendered = shown
                when {
                    error != null -> BasicText(
                        error!!,
                        style = VaultType.Body.copy(color = Vault.TextSecondary),
                    )
                    rendered == null -> BasicText(
                        "Opening…",
                        style = VaultType.Body.copy(color = Vault.TextSecondary),
                    )
                    else -> {
                        val image = remember(rendered) { rendered.bitmap.asImageBitmap() }
                        val maxScroll = (rendered.height - area.height).coerceAtLeast(0)
                        val y = if (rendered.zoom == Zoom.Width) scrollY.coerceIn(0, maxScroll) else 0
                        Canvas(Modifier.fillMaxSize()) {
                            val drawWidth = min(rendered.width, size.width.toInt())
                            val drawHeight = min(rendered.height - y, size.height.toInt())
                            val left = ((size.width - drawWidth) / 2f).toInt().coerceAtLeast(0)
                            val top = if (rendered.zoom == Zoom.Fit) {
                                ((size.height - drawHeight) / 2f).toInt().coerceAtLeast(0)
                            } else {
                                0
                            }
                            drawImage(
                                image = image,
                                srcOffset = IntOffset(0, y),
                                srcSize = IntSize(drawWidth, drawHeight),
                                dstOffset = IntOffset(left, top),
                                dstSize = IntSize(drawWidth, drawHeight),
                            )
                        }
                    }
                }
            }
            Column(
                Modifier.fillMaxWidth().background(Vault.Surface).padding(horizontal = 40.dp, vertical = 10.dp),
            ) {
                if (!barFocused) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(22.dp),
                    ) {
                        BasicText(
                            file.name,
                            Modifier.weight(1f),
                            style = VaultType.Meta.copy(color = Vault.TextPrimary),
                            maxLines = 1,
                            overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                        )
                        MicroLabel(if (pageCount > 0) "PAGE ${page + 1} / $pageCount" else "")
                        MicroLabel(if (zoom == Zoom.Fit) "WHOLE PAGE" else "FIT WIDTH")
                        MicroLabel("← → PAGE")
                        MicroLabel("OK ZOOM")
                        if (zoom == Zoom.Width) MicroLabel("↑ ↓ SCROLL")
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
        if (showInfo) {
            FileInfoPanel(path = file.path, name = file.name) { showInfo = false }
        }
    }
}

private fun renderPage(doc: PdfDoc, index: Int, areaWidth: Int, areaHeight: Int, zoom: Zoom): Rendered {
    val pdfPage = doc.renderer.openPage(index)
    try {
        val pageWidth = pdfPage.width.coerceAtLeast(1)
        val pageHeight = pdfPage.height.coerceAtLeast(1)
        var scale = when (zoom) {
            Zoom.Fit -> min(areaWidth.toFloat() / pageWidth, areaHeight.toFloat() / pageHeight)
            Zoom.Width -> areaWidth.toFloat() / pageWidth
        }
        var width = (pageWidth * scale).toInt().coerceAtLeast(1)
        var height = (pageHeight * scale).toInt().coerceAtLeast(1)
        if (width.toLong() * height > MAX_PAGE_PIXELS) {
            val shrink = Math.sqrt(MAX_PAGE_PIXELS.toDouble() / (width.toLong() * height)).toFloat()
            scale *= shrink
            width = (pageWidth * scale).toInt().coerceAtLeast(1)
            height = (pageHeight * scale).toInt().coerceAtLeast(1)
        }
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        bitmap.eraseColor(AndroidColor.WHITE) // PDF pages are transparent until painted
        pdfPage.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
        return Rendered(bitmap, index, zoom, width, height)
    } finally {
        pdfPage.close()
    }
}
