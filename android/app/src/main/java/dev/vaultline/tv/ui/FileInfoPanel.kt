package dev.vaultline.tv.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.scrollBy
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.unit.dp
import dev.vaultline.tv.core.MediaInfo
import kotlinx.coroutines.launch

private sealed interface InfoRow {
    data class Header(val title: String) : InfoRow
    data class Field(val key: String, val value: String) : InfoRow
    data object Gap : InfoRow
}

/** True for the remote's INFO key (and the keyboard's `I`), the standard "show details" key. */
fun isInfoKey(key: Key): Boolean = key == Key.Info || key == Key.I

/**
 * The same test on a whole key event. The Android keycode is checked too:
 * KEYCODE_INFO (358) did not arrive as Compose's `Key.Info` on the TCL remote.
 */
fun isInfoEvent(event: KeyEvent): Boolean =
    isInfoKey(event.key) || event.nativeKeyEvent.keyCode == 358

/**
 * Full-screen report for one file: every section from [MediaInfo], scrolled with the D-pad.
 * Mount it from anywhere a file is shown (browser, image viewer, player, text viewer, PDF):
 *
 *     if (showInfo) FileInfoPanel(path = file.path, name = file.name) { showInfo = false }
 *
 * UP/DOWN scroll a few rows, CH+/CH- (or PAGE UP/DOWN) scroll a screen, BACK or INFO closes.
 * Nothing here blocks: the report loads off the main thread and the panel shows "Reading…".
 */
@Composable
fun FileInfoPanel(path: String, name: String, onClose: () -> Unit) {
    var report by remember(path) { mutableStateOf<MediaInfo.Report?>(null) }
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val focus = remember { FocusRequester() }

    LaunchedEffect(path) { report = MediaInfo.load(path) }
    // One frame of delay: inside a viewer the panel is composed in the same
    // pass as the viewer's own focusable box, and an immediate request was
    // lost there (the panel opened but keys kept going to the viewer).
    LaunchedEffect(Unit) {
        kotlinx.coroutines.delay(80)
        val result = runCatching { focus.requestFocus() }
        android.util.Log.i("Vaultline", "info panel focus=$result")
    }
    BackHandler {
        android.util.Log.i("Vaultline", "info panel back")
        onClose()
    }

    val rows = remember(report) {
        val list = ArrayList<InfoRow>()
        report?.sections?.forEachIndexed { index, section ->
            if (index > 0) list += InfoRow.Gap
            list += InfoRow.Header(section.title)
            section.fields.forEach { (k, v) -> list += InfoRow.Field(k, v) }
        }
        list
    }

    Box(
        Modifier
            .fillMaxSize()
            .background(Vault.Bg)
            .focusRequester(focus)
            .focusable()
            .onKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onKeyEvent false
                when {
                    isInfoEvent(event) || event.key == Key.Back -> {
                        onClose()
                        true
                    }
                    event.key == Key.DirectionDown -> {
                        scope.launch { listState.scrollBy(180f) }
                        true
                    }
                    event.key == Key.DirectionUp -> {
                        scope.launch { listState.scrollBy(-180f) }
                        true
                    }
                    event.key == Key.PageDown || event.key == Key.ChannelDown -> {
                        scope.launch { listState.scrollBy(900f) }
                        true
                    }
                    event.key == Key.PageUp || event.key == Key.ChannelUp -> {
                        scope.launch { listState.scrollBy(-900f) }
                        true
                    }
                    else -> false
                }
            },
    ) {
        Column(Modifier.fillMaxSize().padding(horizontal = 56.dp, vertical = 28.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                MicroLabel("FILE INFORMATION", color = Vault.Accent)
                BasicText(
                    name,
                    Modifier.weight(1f),
                    style = VaultType.Title.copy(color = Vault.TextPrimary),
                    maxLines = 1,
                    overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                )
                report?.kind?.let { MicroLabel(it.uppercase()) }
            }
            Spacer(Modifier.height(14.dp))
            Box(Modifier.fillMaxWidth().height(1.dp).background(Vault.Hairline))
            Spacer(Modifier.height(10.dp))

            if (report == null) {
                BasicText("Reading the file…", style = VaultType.Body.copy(color = Vault.TextSecondary))
            } else {
                LazyColumn(Modifier.weight(1f).fillMaxWidth(), state = listState) {
                    items(rows.size) { index ->
                        when (val row = rows[index]) {
                            is InfoRow.Header -> Box(
                                Modifier
                                    .fillMaxWidth()
                                    .background(Vault.Surface)
                                    .padding(horizontal = 14.dp, vertical = 8.dp),
                            ) {
                                MicroLabel(row.title.uppercase(), color = Vault.Accent)
                            }
                            is InfoRow.Field -> Row(
                                Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 5.dp),
                                horizontalArrangement = Arrangement.spacedBy(20.dp),
                            ) {
                                BasicText(
                                    row.key,
                                    Modifier.width(320.dp),
                                    style = VaultType.Meta.copy(color = Vault.TextMuted),
                                )
                                BasicText(
                                    row.value,
                                    Modifier.weight(1f),
                                    style = VaultType.Body.copy(color = Vault.TextPrimary),
                                )
                            }
                            InfoRow.Gap -> Spacer(Modifier.height(14.dp))
                        }
                    }
                }
            }
            Spacer(Modifier.height(10.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(22.dp)) {
                MicroLabel("↑ ↓ SCROLL")
                MicroLabel("CH+ / CH-  PAGE")
                MicroLabel("INFO / BACK  CLOSE")
            }
        }
    }
}
