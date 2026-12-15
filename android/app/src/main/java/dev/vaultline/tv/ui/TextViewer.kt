package dev.vaultline.tv.ui

import androidx.activity.compose.BackHandler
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
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.vaultline.core.NativeBridge
import dev.vaultline.tv.data.FileRow
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** Lines per screen at 18sp mono on a 720p panel, with room for chrome. */
private const val PAGE_LINES = 24

/** Characters kept per display line; longer lines wrap. */
private const val MAX_LINE_CHARS = 112

/** Bound on display lines so a 512 KB single-line JSON cannot stall layout. */
private const val MAX_DISPLAY_LINES = 20_000

private const val TEXT_MAX_BYTES = 512 * 1024

/** Characters moved per LEFT/RIGHT press when panning a table. */
private const val H_STEP = 24

/** Longest display line kept for a table (the rest is never reachable by panning). */
private const val MAX_TABLE_LINE = 600

/**
 * Paged text preview. Paging instead of one huge scrollable Text on purpose:
 * laying out 512 KB of text on an ARMv7 TV would cost hundreds of milliseconds
 * per key press, while a 24-line page lays out in a frame.
 */
@Composable
fun TextViewer(file: FileRow, onClose: () -> Unit) {
    var lines by remember { mutableStateOf<List<String>?>(null) }
    var page by remember { mutableIntStateOf(0) }
    var info by remember { mutableStateOf<TextInfo?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var showInfo by remember { mutableStateOf(false) }
    var barFocused by remember { mutableStateOf(false) }
    var barIndex by remember { mutableIntStateOf(0) }
    val barItems = listOf(BarItem("INFO"), BarItem("CLOSE"))
    // Table views (spreadsheets, CSV) are wider than the screen: LEFT/RIGHT pan them.
    var hOffset by remember { mutableIntStateOf(0) }
    val isTable = info?.encoding?.contains("table") == true
    val focusRequester = remember { FocusRequester() }

    LaunchedEffect(file.path) {
        val started = android.os.SystemClock.elapsedRealtime()
        val result = withContext(Dispatchers.IO) { runCatching { readText(file.path) } }
        result
            .onSuccess { preview ->
                lines = wrapLines(preview.text, wrap = !preview.encoding.contains("table"))
                info = preview
                android.util.Log.i(
                    "Vaultline",
                    "text path=${file.path} bytes=${preview.bytes} lines=${preview.lines} " +
                        "encoding=${preview.encoding} truncated=${preview.truncated} " +
                        "ms=${android.os.SystemClock.elapsedRealtime() - started}",
                )
            }
            .onFailure {
                error = it.message ?: "This file could not be opened."
                android.util.Log.w("Vaultline", "text failed path=${file.path} why=${it.message}")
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

    val pageCount = (((lines?.size ?: 0) + PAGE_LINES - 1) / PAGE_LINES).coerceAtLeast(1)

    fun move(delta: Int) {
        page = (page + delta).coerceIn(0, pageCount - 1)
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
                when (event.key) {
                    Key.DirectionDown, Key.ChannelDown -> {
                        if (event.key == Key.DirectionDown && page >= pageCount - 1) {
                            barFocused = true
                            barIndex = 0
                        } else {
                            move(1)
                        }
                        true
                    }
                    Key.DirectionUp, Key.ChannelUp -> {
                        move(-1)
                        true
                    }
                    Key.DirectionRight -> if (isTable) {
                        hOffset += H_STEP
                        true
                    } else {
                        false
                    }
                    Key.DirectionLeft -> if (isTable) {
                        hOffset = (hOffset - H_STEP).coerceAtLeast(0)
                        true
                    } else {
                        false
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
        Column(Modifier.fillMaxSize().padding(horizontal = 40.dp)) {
            Spacer(Modifier.height(16.dp))
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                BasicText(
                    file.name,
                    Modifier.weight(1f),
                    style = VaultType.Body.copy(color = Vault.TextPrimary),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                BasicText(
                    if (lines.isNullOrEmpty()) "" else "${page + 1} / $pageCount",
                    style = VaultType.Micro.copy(color = Vault.TextMuted, letterSpacing = 1.2.sp),
                )
            }
            Spacer(Modifier.height(10.dp))
            Box(Modifier.weight(1f).fillMaxWidth()) {
                when {
                    error != null -> BasicText(
                        error!!,
                        Modifier.align(Alignment.Center),
                        style = VaultType.Body.copy(color = Vault.TextSecondary),
                    )
                    lines == null -> BasicText(
                        "Reading…",
                        Modifier.align(Alignment.Center),
                        style = VaultType.Body.copy(color = Vault.TextSecondary),
                    )
                    else -> {
                        val all = lines.orEmpty()
                        val from = (page * PAGE_LINES).coerceAtMost(all.size)
                        val to = (from + PAGE_LINES).coerceAtMost(all.size)
                        Column(Modifier.fillMaxSize()) {
                            for (index in from until to) {
                                BasicText(
                                    all[index].drop(hOffset).ifEmpty { " " },
                                    Modifier.padding(vertical = 1.dp),
                                    style = VaultType.Mono.copy(color = Vault.TextSecondary),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }
                }
            }
            Column(Modifier.fillMaxWidth().padding(vertical = 10.dp)) {
                if (!barFocused) {
                    Row(horizontalArrangement = Arrangement.spacedBy(22.dp)) {
                        MicroLabel("↑ ↓ PAGE")
                        if (isTable) MicroLabel("← → PAN")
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

@Composable
private fun TextInfoPanel(info: TextInfo, modifier: Modifier) {
    Column(modifier.background(Vault.Surface).padding(18.dp)) {
        MicroLabel("TEXT", color = Vault.Accent)
        Spacer(Modifier.height(10.dp))
        Fact("ENCODING", info.encoding)
        Fact("SIZE", NativeBridge.formatBytes(info.bytes))
        Fact("LINES", info.lines.toString())
        Fact("PREVIEW", if (info.truncated) "Truncated" else "Complete")
    }
}

@Composable
private fun Fact(label: String, value: String) {
    Row(Modifier.padding(vertical = 3.dp)) {
        BasicText(
            label,
            Modifier.width(96.dp),
            style = VaultType.Micro.copy(color = Vault.TextMuted, letterSpacing = 1.2.sp),
        )
        BasicText(value, style = VaultType.Meta.copy(color = Vault.TextPrimary))
    }
}

private data class TextInfo(
    val text: String,
    val bytes: Long,
    val truncated: Boolean,
    val encoding: String,
    val lines: Int,
)

private fun readText(path: String): TextInfo {
    val raw = NativeBridge.readText(path, TEXT_MAX_BYTES)
        ?: throw IllegalStateException("The native reader did not answer.")
    val json = JSONObject(raw)
    if (json.has("error") && !json.isNull("error")) {
        throw IllegalStateException(json.optString("message", "This file cannot be shown as text."))
    }
    return TextInfo(
        text = json.optString("text", ""),
        bytes = json.optLong("bytes", 0),
        truncated = json.optBoolean("truncated", false),
        encoding = json.optString("encoding", "UTF-8"),
        lines = json.optInt("lines", 0),
    )
}

/**
 * Splits logical lines into display lines: CRLF stripped, tabs expanded, and
 * long lines wrapped so one huge JSON line still pages sanely.
 */
private fun wrapLines(text: String, wrap: Boolean = true): List<String> {
    if (text.isEmpty()) return listOf("")
    val out = ArrayList<String>(text.count { it == '\n' } + 1)
    var start = 0
    while (start <= text.length && out.size < MAX_DISPLAY_LINES) {
        val newline = text.indexOf('\n', start)
        val end = if (newline == -1) text.length else newline
        val raw = text.substring(start, end).trimEnd('\r').replace("\t", "    ")
        if (!wrap) {
            out.add(raw.take(MAX_TABLE_LINE))
        } else if (raw.length <= MAX_LINE_CHARS) {
            out.add(raw)
        } else {
            var offset = 0
            while (offset < raw.length && out.size < MAX_DISPLAY_LINES) {
                val stop = (offset + MAX_LINE_CHARS).coerceAtMost(raw.length)
                out.add(raw.substring(offset, stop))
                offset = stop
            }
        }
        if (newline == -1) break
        start = newline + 1
    }
    return out
}
