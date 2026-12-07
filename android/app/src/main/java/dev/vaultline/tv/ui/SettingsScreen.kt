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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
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
import dev.vaultline.tv.core.ThumbnailStore
import dev.vaultline.tv.data.PHOTO_MAX_DIMS
import dev.vaultline.tv.data.Settings
import dev.vaultline.tv.data.SettingsStore
import dev.vaultline.tv.data.SortKey
import dev.vaultline.tv.data.ViewMode
import kotlinx.coroutines.delay
import java.util.Locale

/**
 * One settings row. `adjust` is what LEFT/RIGHT does; `activate` is what OK does
 * when it is not simply "the same as RIGHT".
 */
private class SettingRow(
    val header: String?,
    val label: String,
    val detail: String,
    val value: (Settings) -> String,
    val adjust: ((SettingsStore) -> Unit)? = null,
    val activate: ((SettingsStore) -> Unit)? = null,
)

private fun nextSort(key: SortKey): SortKey = key.next()

private fun cyclePhotoDim(current: Int): Int {
    val index = PHOTO_MAX_DIMS.indexOf(current)
    return PHOTO_MAX_DIMS[if (index < 0) 1 else (index + 1) % PHOTO_MAX_DIMS.size]
}

private fun formatBytesCached(bytes: Long): String = when {
    bytes <= 0 -> "Empty"
    bytes < 1024L * 1024L -> "${bytes / 1024} KB"
    else -> String.format(Locale.US, "%.1f MB", bytes / (1024.0 * 1024.0))
}

/**
 * Settings screen.
 *
 * D-pad model, same as everywhere else in the app: UP/DOWN move, LEFT/RIGHT
 * change a value, OK activates an action, BACK returns to the browser. Values
 * apply immediately — there is no Save button to forget.
 */
@Composable
fun SettingsScreen(store: SettingsStore, onClose: () -> Unit) {
    var index by remember { mutableIntStateOf(0) }
    var cacheBytes by remember { mutableLongStateOf(ThumbnailStore.diskBytes()) }
    var cacheCount by remember { mutableIntStateOf(ThumbnailStore.diskCount()) }
    var flash by remember { mutableStateOf<String?>(null) }
    var pendingClear by remember { mutableStateOf(false) }
    val focusRequester = remember { FocusRequester() }
    val listState = rememberLazyListState()
    val settings = store.current.value

    val rows = listOf(
        SettingRow(
            header = "BROWSING",
            label = "Layout",
            detail = "Grid shows previews; list fits more names on screen.",
            value = { it.layout.label() },
            adjust = { s -> s.set { it.copy(layout = if (it.layout == ViewMode.Grid) ViewMode.List else ViewMode.Grid) } },
        ),
        SettingRow(
            header = null,
            label = "Sort by",
            detail = "Size and date need file metadata, so the first pass reads every entry.",
            value = { it.sort.label },
            adjust = { s -> s.set { it.copy(sort = nextSort(it.sort)) } },
        ),
        SettingRow(
            header = null,
            label = "Order",
            detail = "Direction of the current sort.",
            value = { if (it.sortDesc) "Descending" else "Ascending" },
            adjust = { s -> s.set { it.copy(sortDesc = !it.sortDesc) } },
        ),
        SettingRow(
            header = null,
            label = "Thumbnails",
            detail = "Previews for photos and videos in the grid and list.",
            value = { if (it.thumbnails) "On" else "Off" },
            adjust = { s -> s.set { it.copy(thumbnails = !it.thumbnails) } },
        ),
        SettingRow(
            header = "MEDIA",
            label = "Photo detail",
            detail = "Longest edge decoded for the full-screen viewer. 1280 matches this panel.",
            value = { "${it.photoMaxDim} px" },
            adjust = { s -> s.set { it.copy(photoMaxDim = cyclePhotoDim(it.photoMaxDim)) } },
        ),
        SettingRow(
            header = null,
            label = "Fast JPEG path",
            detail = "Use the platform's NEON JPEG decoder above 8 MP; it is about 3× faster here.",
            value = { if (it.platformJpeg) "On" else "Rust only" },
            adjust = { s -> s.set { it.copy(platformJpeg = !it.platformJpeg) } },
        ),
        SettingRow(
            header = null,
            label = "Thumbnail quality",
            detail = "JPEG quality of cached previews. Lower is smaller and quicker.",
            value = { "${it.thumbnailQuality}" },
            adjust = { s ->
                val next = when (settings.thumbnailQuality) {
                    68 -> 76
                    76 -> 86
                    else -> 68
                }
                s.set { value -> value.copy(thumbnailQuality = next) }
            },
        ),
        SettingRow(
            header = null,
            label = "Resume video",
            detail = "Continue where you stopped on files longer than a minute.",
            value = { if (it.resumeVideo) "On" else "Off" },
            adjust = { s -> s.set { it.copy(resumeVideo = !it.resumeVideo) } },
        ),
        SettingRow(
            header = "STORAGE",
            label = "Thumbnail cache",
            detail = "Cached JPEG previews. Clearing them costs one re-decode per file.",
            value = { "$cacheCount files · ${formatBytesCached(cacheBytes)}" },
            activate = {
                flash = "Clearing…"
                pendingClear = true
            },
        ),
        SettingRow(
            header = null,
            label = "Reset settings",
            detail = "Back to the defaults, including layout and sort. Cache is untouched.",
            value = { "Defaults" },
            activate = { s ->
                s.reset()
                flash = "Settings reset"
            },
        ),
        SettingRow(
            header = "SYSTEM",
            label = "Timing strip",
            detail = "Show native and wall timings for folder reads in the status strip.",
            value = { if (it.showTimings) "On" else "Off" },
            adjust = { s -> s.set { it.copy(showTimings = !it.showTimings) } },
        ),
        SettingRow(
            header = null,
            label = "Core",
            detail = "The Rust library linked into this build.",
            value = { coreLabel() },
        ),
    )

    LaunchedEffect(pendingClear) {
        if (!pendingClear) return@LaunchedEffect
        delay(60)
        ThumbnailStore.clear()
        cacheBytes = ThumbnailStore.diskBytes()
        cacheCount = ThumbnailStore.diskCount()
        pendingClear = false
        flash = "Thumbnail cache cleared"
    }

    LaunchedEffect(flash) {
        if (flash == null) return@LaunchedEffect
        delay(2_500)
        flash = null
    }

    LaunchedEffect(index) {
        runCatching { listState.animateScrollToItem(index) }
    }

    LaunchedEffect(Unit) { runCatching { focusRequester.requestFocus() } }

    BackHandler { onClose() }

    Box(
        Modifier
            .fillMaxSize()
            .background(Vault.Bg)
            .padding(horizontal = Vault.Gutter, vertical = 28.dp)
            .focusRequester(focusRequester)
            .focusable()
            .onKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onKeyEvent false
                val repeat = event.nativeKeyEvent.repeatCount > 0
                when (event.key) {
                    Key.DirectionUp -> {
                        index = (index - 1).coerceAtLeast(0)
                        true
                    }
                    Key.DirectionDown -> {
                        index = (index + 1).coerceAtMost(rows.lastIndex)
                        true
                    }
                    Key.DirectionLeft -> {
                        rows[index].adjust?.invoke(store)
                        true
                    }
                    Key.DirectionRight -> {
                        rows[index].adjust?.invoke(store)
                        true
                    }
                    Key.DirectionCenter, Key.Enter -> {
                        if (!repeat) {
                            val row = rows[index]
                            when {
                                row.activate != null -> row.activate.invoke(store)
                                row.adjust != null -> row.adjust.invoke(store)
                            }
                        }
                        true
                    }
                    Key.Back, Key.Escape -> {
                        onClose()
                        true
                    }
                    else -> false
                }
            },
    ) {
        Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().height(44.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.width(4.dp).height(28.dp).background(Vault.Accent))
            Spacer(Modifier.width(14.dp))
            BasicText("SETTINGS", style = VaultType.Title.copy(color = Vault.TextPrimary))
            Spacer(Modifier.weight(1f))
            MicroLabel("↑ ↓ MOVE   ← → CHANGE   OK APPLY   BACK DONE")
        }
        Spacer(Modifier.height(10.dp))
        Hairline()

        LazyColumn(
            state = listState,
            modifier = Modifier.weight(1f).fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            items(rows.size) { i ->
                val row = rows[i]
                if (row.header != null) {
                    Column(Modifier.padding(top = 14.dp, bottom = 8.dp)) {
                        MicroLabel(row.header, color = Vault.Accent)
                    }
                }
                SettingsRowView(
                    row = row,
                    settings = settings,
                    focused = index == i,
                )
            }
            item {
                Spacer(Modifier.height(20.dp))
            }
        }

        Hairline()
        Row(Modifier.fillMaxWidth().height(46.dp), verticalAlignment = Alignment.CenterVertically) {
            BasicText(
                flash ?: "Changes apply immediately and are kept across restarts.",
                Modifier.weight(1f),
                style = VaultType.Meta.copy(
                    color = if (flash != null) Vault.Accent else Vault.TextMuted,
                ),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            MicroLabel("BACK FILES")
        }
        }
    }
}

@Composable
private fun SettingsRowView(row: SettingRow, settings: Settings, focused: Boolean) {
    FocusFrame(focused, Modifier.fillMaxWidth()) {
        Row(
            Modifier.padding(horizontal = 14.dp, vertical = 9.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                BasicText(
                    row.label,
                    style = VaultType.BodyStrong.copy(color = Vault.TextPrimary),
                )
                BasicText(
                    row.detail,
                    style = VaultType.Meta.copy(color = Vault.TextMuted),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Spacer(Modifier.width(18.dp))
            BasicText(
                row.value(settings),
                style = VaultType.Meta.copy(
                    color = if (focused) Vault.Accent else Vault.TextSecondary,
                ),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.width(10.dp))
            BasicText(
                if (row.adjust != null) "‹ ›" else "OK",
                style = VaultType.Micro.copy(
                    color = if (focused) Vault.Accent else Vault.TextMuted,
                ),
            )
        }
    }
}

private fun ViewMode.label(): String = if (this == ViewMode.Grid) "Grid" else "List"

private fun coreLabel(): String = runCatching {
    val json = org.json.JSONObject(NativeBridge.probe())
    val version = json.optString("version", "?")
    val arch = json.optString("arch", "?")
    val contract = json.optInt("contract", 0)
    "$version · $arch · c$contract"
}.getOrDefault("Unavailable")
