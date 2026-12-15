package dev.vaultline.tv.ui

import android.text.format.DateFormat
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.vaultline.core.NativeBridge
import dev.vaultline.tv.core.FileOps
import dev.vaultline.tv.core.ThumbnailStore
import dev.vaultline.tv.core.VolumeWatcher
import dev.vaultline.tv.data.FileClipboard
import dev.vaultline.tv.data.FileRow
import dev.vaultline.tv.data.SettingsStore
import dev.vaultline.tv.data.SortKey
import dev.vaultline.tv.data.StatInfo
import dev.vaultline.tv.data.StorageRepository
import dev.vaultline.tv.data.ViewMode
import dev.vaultline.tv.data.VolumeInfo
import dev.vaultline.tv.data.VolumeState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private enum class Zone { Rail, Content, Bar }

private data class LoadError(val code: String, val message: String)

@Composable
fun BrowserScreen(
    repo: StorageRepository,
    settings: SettingsStore,
    initialPath: String?,
    initialPlay: String? = null,
    sessionToken: String = "",
    openSettingsOnStart: Boolean = false,
    onExit: () -> Unit,
) {
    var volumes by remember { mutableStateOf<List<VolumeInfo>>(emptyList()) }
    var volumeIndex by remember { mutableIntStateOf(0) }
    var path by remember { mutableStateOf("") }
    var rows by remember { mutableStateOf<List<FileRow>>(emptyList()) }
    var selected by remember { mutableIntStateOf(0) }
    var railIndex by remember { mutableIntStateOf(0) }
    var zone by remember { mutableStateOf(Zone.Content) }
    var mode by remember { mutableStateOf(settings.current.value.layout) }
    var sortKey by remember { mutableStateOf(settings.current.value.sort) }
    var sortDesc by remember { mutableStateOf(settings.current.value.sortDesc) }
    var loading by remember { mutableStateOf(true) }
    var error by remember { mutableStateOf<LoadError?>(null) }
    var refreshToken by remember { mutableIntStateOf(0) }
    var barIndex by remember { mutableIntStateOf(0) }
    var showSettings by remember { mutableStateOf(openSettingsOnStart) }
    var detailsFor by remember { mutableStateOf<FileRow?>(null) }
    var infoFor by remember { mutableStateOf<FileRow?>(null) }
    var photoSet by remember { mutableStateOf<List<FileRow>?>(null) }
    var photoStart by remember { mutableIntStateOf(0) }
    var playingFile by remember { mutableStateOf<FileRow?>(null) }
    var textFile by remember { mutableStateOf<FileRow?>(null) }
    var pdfFile by remember { mutableStateOf<FileRow?>(null) }
    var pendingPlay by remember { mutableStateOf(initialPlay) }
    var confirmExit by remember { mutableStateOf(false) }
    var exitChoice by remember { mutableIntStateOf(0) }
    var nativeMs by remember { mutableIntStateOf(0) }
    var wallMs by remember { mutableIntStateOf(0) }
    var stats by remember { mutableStateOf<Map<String, StatInfo>>(emptyMap()) }

    // File operations: marks, select mode, the second action-bar page, and the
    // running operation. The clipboard itself is app-wide (FileClipboard).
    var marked by remember { mutableStateOf<Set<String>>(emptySet()) }
    var selectMode by remember { mutableStateOf(false) }
    var barPage by remember { mutableIntStateOf(0) }
    var banner by remember { mutableStateOf<String?>(null) }
    var confirmDelete by remember { mutableStateOf<List<FileRow>?>(null) }
    var deleteChoice by remember { mutableIntStateOf(0) }
    var opState by remember { mutableStateOf<FileOps.Progress?>(null) }
    var opToken by remember { mutableStateOf(FileOps.CancelToken()) }
    var keepSelection by remember { mutableStateOf(false) }
    val clipboard = FileClipboard.current.value
    val cutPaths = remember(clipboard) { FileClipboard.cutPaths() }

    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val watcher = remember { VolumeWatcher(context, repo) }
    DisposableEffect(watcher) { onDispose { watcher.stop() } }

    val gridState = rememberLazyGridState()
    val listState = rememberLazyListState()
    val focusRequester = remember { FocusRequester() }
    val dateFormat = remember { SimpleDateFormat("d MMM yyyy  HH:mm", Locale.getDefault()) }

    val volume = volumes.getOrNull(volumeIndex)

    LaunchedEffect(Unit) {
        val loaded = withContext(Dispatchers.IO) {
            runCatching { repo.volumes() }.getOrDefault(emptyList())
        }
        volumes = loaded
        watcher.start(loaded)
        if (loaded.isNotEmpty()) {
            val start = initialPath?.takeIf { it.isNotBlank() && java.io.File(it).exists() }
            val index = start?.let { target ->
                val found = loaded.indexOfFirst {
                    target == it.path || target.startsWith(it.path.trimEnd('/') + "/")
                }
                if (found >= 0) found else 0
            } ?: 0
            volumeIndex = index
            railIndex = index
            path = start ?: loaded[index].path
        } else {
            loading = false
            error = LoadError("no_volumes", "No storage volumes are visible yet.")
        }
    }

    LaunchedEffect(path, sortKey, sortDesc, refreshToken) {
        if (path.isEmpty()) return@LaunchedEffect
        loading = true
        error = null
        stats = emptyMap()
        val began = android.os.SystemClock.elapsedRealtime()
        // Name sorting is the fast path: readdir + d_type only. Sorting by size
        // or date genuinely needs every entry's metadata, so it pays the stat
        // cost once instead of lying about the order.
        val detailed = sortKey != SortKey.Name
        val json = withContext(Dispatchers.IO) {
            runCatching {
                NativeBridge.list(path, sortKey.wire, if (sortDesc) "desc" else "asc", detailed)
            }.getOrNull()
        }
        wallMs = (android.os.SystemClock.elapsedRealtime() - began).toInt()
        val (parsedRows, parsedError, ms) = parseListing(json)
        rows = parsedRows
        error = parsedError
        nativeMs = ms
        selected = if (keepSelection) selected.coerceIn(0, (parsedRows.size - 1).coerceAtLeast(0)) else 0
        keepSelection = false
        loading = false
        android.util.Log.i(
            "Vaultline",
            "list path=$path entries=${parsedRows.size} core=${ms}ms wall=${wallMs}ms detailed=$detailed",
        )
    }

    // Metadata for what is on screen, not for the whole folder. This is what
    // keeps a 10k-entry listing fast while the grid still shows real sizes.
    LaunchedEffect(rows, selected, sortKey) {
        if (rows.isEmpty() || sortKey != SortKey.Name) return@LaunchedEffect
        val from = (selected - 8).coerceAtLeast(0)
        val to = (selected + 56).coerceAtMost(rows.lastIndex)
        val missing = rows.subList(from, to + 1)
            .filter { !it.isDir && !it.metaLoaded && !stats.containsKey(it.path) }
        if (missing.isEmpty()) return@LaunchedEffect
        val json = withContext(Dispatchers.IO) {
            runCatching { NativeBridge.statMany(missing.map { it.path }.toTypedArray()) }
                .onFailure { android.util.Log.w("Vaultline", "statMany failed: ${it.message}") }
                .getOrNull()
        } ?: return@LaunchedEffect
        val fetched = parseStats(json)
        android.util.Log.i("Vaultline", "stats requested=${missing.size} returned=${fetched.size}")
        stats = stats + fetched
    }

    LaunchedEffect(selected, mode) {
        if (rows.isEmpty()) return@LaunchedEffect
        if (mode == ViewMode.Grid) {
            gridState.animateScrollToItem(selected.coerceIn(0, rows.lastIndex))
        } else {
            listState.animateScrollToItem(selected.coerceIn(0, rows.lastIndex))
        }
    }

    // Warm the previews just past the cursor, so a tile is already decoded by
    // the time it is scrolled to. It only runs on spare CPU (ThumbnailStore
    // backs off for anything on screen) and never repeats a file in a session.
    LaunchedEffect(rows, selected, settings.current.value.thumbnails, settings.current.value.thumbnailQuality) {
        val thumbSettings = settings.current.value
        if (rows.isEmpty() || !thumbSettings.thumbnails) return@LaunchedEffect
        val from = (selected - 6).coerceAtLeast(0)
        val ahead = rows.drop(from).take(48)
            .filter { !it.isDir && (it.cls == "image" || it.cls == "video") }
            .map { it.path to it.cls }
        ThumbnailStore.prefetch(ahead, THUMB_WIDTH, thumbSettings.thumbnailQuality)
    }

    LaunchedEffect(Unit) {
        runCatching { focusRequester.requestFocus() }
    }

    LaunchedEffect(path) { marked = emptySet() }

    // Messages fade on their own; a newer one restarts the clock.
    LaunchedEffect(banner) {
        val shown = banner ?: return@LaunchedEffect
        delay(5_000)
        if (banner == shown) banner = null
    }

    fun goUp(): Boolean {
        val root = volume?.path?.trimEnd('/') ?: return false
        val current = path.trimEnd('/')
        if (current.length <= root.length) return false
        val parent = current.substringBeforeLast('/', root)
        path = parent.ifEmpty { root }
        return true
    }

    fun open(index: Int) {
        val row = rows.getOrNull(index) ?: return
        if (row.isDir) {
            path = row.path
            selected = 0
            zone = Zone.Content
            return
        }
        when (row.cls) {
            "image" -> {
                val gallery = rows.filter { it.cls == "image" }
                photoStart = gallery.indexOfFirst { it.path == row.path }.coerceAtLeast(0)
                photoSet = gallery
            }
            "video", "audio" -> playingFile = row
            "document" -> when {
                row.name.endsWith(".pdf", ignoreCase = true) -> pdfFile = row
                runCatching { NativeBridge.isTextName(row.name) }.getOrDefault(false) -> textFile = row
                else -> detailsFor = row
            }
            // A name that says nothing: open as text if the first bytes look like text.
            "other" -> scope.launch {
                // Size is 0 until `statMany` fills the row, so 0 means "unknown": sniff
                // it. `looksText` reads 8 KB, so an unknown big file costs one small read.
                val text = (row.size == 0L || row.size <= 8L * 1024 * 1024) &&
                    withContext(Dispatchers.IO) { runCatching { NativeBridge.looksText(row.path) }.getOrDefault(false) }
                if (text) textFile = row else detailsFor = row
            }
            else -> detailsFor = row
        }
    }

    // QA/deep-link hook: `am start --es play <file>` opens one file directly,
    // which is what the media-matrix runs use instead of blind key presses.
    LaunchedEffect(rows, pendingPlay) {
        val target = pendingPlay ?: return@LaunchedEffect
        val index = rows.indexOfFirst { it.path == target }
        if (index >= 0) {
            selected = index
            open(index)
            pendingPlay = null
        }
    }

    fun applyVolume(index: Int) {
        val target = volumes.getOrNull(index) ?: return
        if (!target.usable) {
            banner = "${target.label}: ${target.note.ifEmpty { target.typeLabel.lowercase() }}"
            return
        }
        volumeIndex = index
        railIndex = index
        path = target.path
        zone = Zone.Content
        selected = 0
    }

    // --- file operations --------------------------------------------------------

    fun countText(n: Int) = if (n == 1) "1 item" else "$n items"

    // Marked rows win; with nothing marked the focused row is the target, so one
    // file needs no marking at all.
    fun targets(): List<FileRow> =
        if (marked.isNotEmpty()) rows.filter { it.path in marked }
        else listOfNotNull(rows.getOrNull(selected))

    fun toggleMark() {
        val row = rows.getOrNull(selected) ?: return
        marked = if (row.path in marked) marked - row.path else marked + row.path
        selected = (selected + 1).coerceAtMost(rows.lastIndex.coerceAtLeast(0))
    }

    fun markAll() {
        marked = if (marked.size == rows.size) emptySet() else rows.mapTo(HashSet()) { it.path }
    }

    val readOnlyMessage =
        "This drive is read-only. This TV mounts NTFS sticks read-only, so you can copy from it but not change it."

    fun copyToClipboard(cut: Boolean) {
        val chosen = targets()
        if (chosen.isEmpty()) {
            banner = "Nothing to ${if (cut) "cut" else "copy"} here."
            return
        }
        if (cut && volume?.readOnly == true) {
            banner = "$readOnlyMessage Use COPY instead."
            return
        }
        FileClipboard.set(
            if (cut) FileClipboard.Mode.Cut else FileClipboard.Mode.Copy,
            chosen.map { FileClipboard.Item(it.path, it.name, it.isDir) },
            volume?.path.orEmpty(),
        )
        banner = "${if (cut) "Cut" else "Copied"} ${countText(chosen.size)}. Open the destination, then choose PASTE."
        marked = emptySet()
        selectMode = false
        zone = Zone.Content
    }

    fun pasteHere() {
        val clip = FileClipboard.current.value
        if (clip == null) {
            banner = "The clipboard is empty. Choose COPY or CUT on a file first."
            return
        }
        val dest = volume
        if (dest == null || !dest.usable) {
            banner = "This folder is not on a drive that can be written to."
            return
        }
        if (dest.readOnly) {
            banner = readOnlyMessage
            return
        }
        if (clip.mode == FileClipboard.Mode.Cut &&
            clip.items.all { it.path.substringBeforeLast('/') == path.trimEnd('/') }
        ) {
            banner = "Those items are already in this folder."
            return
        }
        val token = FileOps.CancelToken()
        opToken = token
        scope.launch {
            opState = FileOps.Progress("Preparing", "", 0, 0, 0, 0, 0, 0)
            val outcome = FileOps.paste(
                clip = clip,
                destDir = path,
                destRemovable = dest.removable,
                sameVolume = clip.sourceVolume == dest.path,
                token = token,
            ) { opState = it }
            opState = null
            banner = outcome.message
            if (outcome.ok && clip.mode == FileClipboard.Mode.Cut) FileClipboard.clear()
            marked = emptySet()
            keepSelection = true
            refreshToken += 1
            watcher.kick(force = true)
        }
    }

    fun requestDelete() {
        val chosen = targets()
        if (chosen.isEmpty()) return
        if (volume?.readOnly == true) {
            banner = readOnlyMessage
            return
        }
        deleteChoice = 0
        confirmDelete = chosen
    }

    fun startDelete(list: List<FileRow>) {
        val token = FileOps.CancelToken()
        opToken = token
        scope.launch {
            opState = FileOps.Progress("Deleting", "", 0, 0, 0, list.size, 0, 0)
            val outcome = FileOps.delete(
                items = list.map { FileClipboard.Item(it.path, it.name, it.isDir) },
                token = token,
            ) { opState = it }
            opState = null
            banner = outcome.message
            val gone = list.mapTo(HashSet()) { it.path }
            FileClipboard.current.value?.let { clip ->
                if (clip.items.any { it.path in gone }) FileClipboard.clear()
            }
            marked = emptySet()
            selectMode = false
            keepSelection = true
            refreshToken += 1
            watcher.kick(force = true)
        }
    }

    val browseItems = listOf(
        BarItem("UP"),
        BarItem("SORT", sortKey.label),
        BarItem("ORDER", if (sortDesc) "DESC" else "ASC"),
        BarItem("LAYOUT", if (mode == ViewMode.Grid) "GRID" else "LIST"),
        BarItem("RESCAN"),
        BarItem("SETTINGS"),
        BarItem("FILES", clipboard?.let { "${it.items.size}" }),
    )
    val fileItems = listOf(
        BarItem("BACK"),
        BarItem("SELECT", if (selectMode) "ON" else "OFF"),
        BarItem("ALL", if (marked.isNotEmpty()) "${marked.size}" else null),
        BarItem("COPY"),
        BarItem("CUT"),
        BarItem("PASTE", clipboard?.let { "${it.items.size}" }),
        BarItem("DELETE"),
    )
    val barItems = if (barPage == 0) browseItems else fileItems

    // Everything the remote's missing MENU key used to open is a button now, so
    // these also have to persist: the bar and Settings write the same state.
    fun commitBrowsing() {
        settings.set { it.copy(layout = mode, sort = sortKey, sortDesc = sortDesc) }
    }

    fun runBrowseAction(i: Int) {
        when (i) {
            0 -> if (!goUp()) confirmExit = true
            1 -> {
                sortKey = sortKey.next()
                commitBrowsing()
            }
            2 -> {
                sortDesc = !sortDesc
                commitBrowsing()
            }
            3 -> {
                mode = if (mode == ViewMode.Grid) ViewMode.List else ViewMode.Grid
                commitBrowsing()
            }
            4 -> refreshToken += 1
            5 -> showSettings = true
            6 -> {
                barPage = 1
                barIndex = 1
            }
        }
    }

    fun runFileAction(i: Int) {
        when (i) {
            0 -> {
                barPage = 0
                barIndex = 6
            }
            1 -> {
                selectMode = !selectMode
                if (selectMode) zone = Zone.Content
            }
            2 -> markAll()
            3 -> copyToClipboard(false)
            4 -> copyToClipboard(true)
            5 -> pasteHere()
            6 -> requestDelete()
        }
    }

    fun runBarAction(i: Int) {
        if (barPage == 0) runBrowseAction(i) else runFileAction(i)
    }

    // Drives appearing and disappearing while the app is open. A drive that
    // became readable is announced and put under the rail cursor; if the user
    // is idle at a volume root it is opened outright.
    LaunchedEffect(watcher) {
        watcher.updates.collect { update ->
            val previousId = volumes.getOrNull(volumeIndex)?.id
            val previousRail = volumes.getOrNull(railIndex)?.id
            volumes = update.volumes

            val keep = update.volumes.indexOfFirst { it.id == previousId }
            val stillThere = update.volumes.getOrNull(keep)?.usable == true
            if (previousId != null && !stillThere) {
                val fallback = update.volumes.indexOfFirst { it.primary && it.usable }
                    .takeIf { it >= 0 } ?: update.volumes.indexOfFirst { it.usable }
                if (fallback >= 0) {
                    volumeIndex = fallback
                    railIndex = fallback
                    path = update.volumes[fallback].path
                    selected = 0
                    zone = Zone.Content
                    marked = emptySet()
                } else {
                    rows = emptyList()
                    path = ""
                    error = LoadError("no_volumes", "No storage volumes are visible yet.")
                }
                update.removed.firstOrNull()?.let { banner = "${it.label} was removed." }
            } else {
                if (keep >= 0) volumeIndex = keep
                railIndex = update.volumes.indexOfFirst { it.id == previousRail }
                    .takeIf { it >= 0 } ?: volumeIndex
            }

            update.problem.firstOrNull()?.let { bad ->
                banner = if (bad.state == VolumeState.Waiting) {
                    "USB drive detected. Waiting for Android to mount it…"
                } else {
                    "${bad.label}: ${bad.note}"
                }
            }

            update.ready.firstOrNull()?.let { fresh ->
                val index = update.volumes.indexOfFirst { it.id == fresh.id }
                val idle = !showSettings && detailsFor == null && infoFor == null && photoSet == null &&
                    playingFile == null && textFile == null && pdfFile == null && !confirmExit &&
                    confirmDelete == null && opState == null && zone != Zone.Bar &&
                    path == update.volumes.getOrNull(volumeIndex)?.path
                banner = "${fresh.label} connected · ${fresh.typeLabel.lowercase()}"
                if (index >= 0) {
                    if (idle) applyVolume(index) else railIndex = index
                }
            }
        }
    }

    fun syncFromSettings() {
        val saved = settings.current.value
        if (saved.layout != mode) mode = saved.layout
        if (saved.sort != sortKey) sortKey = saved.sort
        if (saved.sortDesc != sortDesc) sortDesc = saved.sortDesc
    }

    BackHandler {
        when {
            opState != null -> opToken.cancelled = true
            confirmDelete != null -> confirmDelete = null
            showSettings -> {
                showSettings = false
                syncFromSettings()
            }
            pdfFile != null -> pdfFile = null
            textFile != null -> textFile = null
            infoFor != null -> infoFor = null
            detailsFor != null -> detailsFor = null
            confirmExit -> confirmExit = false
            zone == Zone.Bar -> zone = Zone.Content
            zone == Zone.Rail -> zone = Zone.Content
            selectMode -> selectMode = false
            !goUp() -> confirmExit = true
        }
    }

    BoxWithConstraints(Modifier.fillMaxSize().background(Vault.Bg)) {
        // Columns must be derived from the content area, not the window: the
        // rail (236 dp), its divider and gutters are not available to the grid.
        val contentWidth = maxWidth - Vault.Gutter * 2 - 257.dp
        val columns = maxOf(2, (contentWidth / 200.dp).toInt())

        fun handleKey(event: KeyEvent, columns: Int): Boolean {
            if (event.type != KeyEventType.KeyDown) return false
            val repeat = event.nativeKeyEvent.repeatCount > 0

            // A running copy/delete owns the screen; BACK (BackHandler) cancels it.
            if (opState != null) return true

            confirmDelete?.let { pending ->
                return when (event.key) {
                    Key.DirectionLeft, Key.DirectionRight -> {
                        deleteChoice = 1 - deleteChoice
                        true
                    }
                    Key.DirectionCenter, Key.Enter -> {
                        if (!repeat) {
                            confirmDelete = null
                            if (deleteChoice == 1) startDelete(pending)
                        }
                        true
                    }
                    else -> false
                }
            }

            if (confirmExit) {
                return when (event.key) {
                    Key.DirectionLeft, Key.DirectionRight -> {
                        exitChoice = 1 - exitChoice
                        true
                    }
                    Key.DirectionCenter, Key.Enter -> {
                        if (!repeat) {
                            if (exitChoice == 1) onExit() else confirmExit = false
                        }
                        true
                    }
                    else -> false
                }
            }

            if (detailsFor != null) {
                return when (event.key) {
                    Key.DirectionCenter, Key.Enter, Key.Menu -> {
                        detailsFor = null
                        true
                    }
                    else -> false
                }
            }

            // INFO on the remote (I on a keyboard): the full report for the
            // focused file. Folders have no report.
            if (isInfoEvent(event) && zone == Zone.Content) {
                if (!repeat) rows.getOrNull(selected)?.takeIf { !it.isDir }?.let { infoFor = it }
                return true
            }

            // USB keyboard shortcuts. The remote reaches all of this through the
            // action bar's FILES page instead.
            if (event.isCtrlPressed) {
                when (event.key) {
                    Key.C -> { if (!repeat) copyToClipboard(false); return true }
                    Key.X -> { if (!repeat) copyToClipboard(true); return true }
                    Key.V -> { if (!repeat) pasteHere(); return true }
                    Key.A -> { if (!repeat) markAll(); return true }
                    else -> {}
                }
            }
            when (event.key) {
                // Key.Delete is Backspace on this keyboard map; 112 is the
                // Android keycode for the forward-delete key.
                Key.Delete, Key(112) -> {
                    if (!repeat) requestDelete()
                    return true
                }
                Key.Spacebar, Key.Insert -> if (zone == Zone.Content) {
                    if (!repeat) toggleMark()
                    return true
                }
                else -> {}
            }

            if (zone == Zone.Bar) {
                return when (event.key) {
                    Key.DirectionLeft -> {
                        barIndex = (barIndex - 1).coerceAtLeast(0)
                        true
                    }
                    Key.DirectionRight -> {
                        barIndex = (barIndex + 1).coerceAtMost(barItems.lastIndex)
                        true
                    }
                    Key.DirectionUp -> {
                        zone = Zone.Content
                        true
                    }
                    Key.DirectionCenter, Key.Enter -> {
                        if (!repeat) runBarAction(barIndex)
                        true
                    }
                    Key.Menu -> {
                        zone = Zone.Content
                        true
                    }
                    else -> false
                }
            }

            return when (event.key) {
                Key.DirectionUp -> {
                    if (zone == Zone.Rail) {
                        railIndex = (railIndex - 1).coerceAtLeast(0)
                    } else {
                        selected = (selected - if (mode == ViewMode.Grid) columns else 1)
                            .coerceAtLeast(0)
                    }
                    true
                }
                Key.DirectionDown -> {
                    val step = if (mode == ViewMode.Grid) columns else 1
                    if (zone == Zone.Rail) {
                        if (railIndex < volumes.lastIndex) {
                            railIndex += 1
                        } else {
                            // Past the last volume the D-pad lands on the action
                            // bar: that is the only way to reach it on a remote
                            // with no MENU key.
                            zone = Zone.Bar
                            barIndex = 0
                        }
                    } else if (selected + step > rows.lastIndex) {
                        zone = Zone.Bar
                        barIndex = 0
                    } else {
                        selected = (selected + step).coerceAtMost(rows.lastIndex.coerceAtLeast(0))
                    }
                    true
                }
                Key.DirectionLeft -> {
                    if (zone == Zone.Rail) {
                        false
                    } else if (mode == ViewMode.List || selected % columns == 0) {
                        zone = Zone.Rail
                        railIndex = volumeIndex
                        true
                    } else {
                        selected = (selected - 1).coerceAtLeast(0)
                        true
                    }
                }
                Key.DirectionRight -> {
                    if (zone == Zone.Rail) {
                        zone = Zone.Content
                        true
                    } else {
                        selected = (selected + 1).coerceAtMost(rows.lastIndex.coerceAtLeast(0))
                        true
                    }
                }
                Key.DirectionCenter, Key.Enter -> {
                    if (!repeat) {
                        if (zone == Zone.Rail) applyVolume(railIndex)
                        else if (selectMode) toggleMark()
                        else open(selected)
                    }
                    true
                }
                Key.Menu -> {
                    // Still accepted when a remote does send it.
                    zone = Zone.Bar
                    barIndex = 0
                    true
                }
                Key.ChannelUp -> {
                    if (zone == Zone.Content) {
                        selected = (selected - columns * 4).coerceAtLeast(0)
                    }
                    true
                }
                Key.ChannelDown -> {
                    if (zone == Zone.Content) {
                        selected = (selected + columns * 4).coerceAtMost(rows.lastIndex.coerceAtLeast(0))
                    }
                    true
                }
                else -> false
            }
        }

        Column(
            Modifier
                .fillMaxSize()
                .padding(horizontal = Vault.Gutter, vertical = 28.dp)
                .focusRequester(focusRequester)
                .focusable()
                .onKeyEvent { handleKey(it, columns) },
        ) {
            TopBar(
                crumbs = breadcrumb(volume, path),
                subtitle = buildString {
                    append(if (mode == ViewMode.Grid) "GRID" else "LIST")
                    append("  ·  ")
                    append(sortKey.label.uppercase())
                    if (sortDesc) append(" ↓")
                    if (!loading) append("  ·  ${rows.size} items")
                },
            )
            Spacer(Modifier.height(14.dp))
            Hairline()

            Row(Modifier.weight(1f).fillMaxWidth()) {
                Column(Modifier.width(236.dp).fillMaxHeight().padding(top = 14.dp, end = 20.dp)) {
                    MicroLabel("STORAGE")
                    Spacer(Modifier.height(10.dp))
                    volumes.forEachIndexed { index, item ->
                        VolumeRow(
                            volume = item,
                            focused = zone == Zone.Rail && railIndex == index,
                            freeText = if (item.usable) bytes(item.free) else item.note,
                            totalText = bytes(item.total),
                        )
                        Spacer(Modifier.height(8.dp))
                    }
                    if (volumes.isEmpty()) {
                        BasicText(
                            "Looking for drives…",
                            style = VaultType.Meta.copy(color = Vault.TextMuted),
                        )
                    }
                }

                Box(Modifier.width(1.dp).fillMaxHeight().background(Vault.Hairline))
                Spacer(Modifier.width(20.dp))

                Column(Modifier.weight(1f).fillMaxHeight()) {
                    when {
                        loading && rows.isEmpty() -> SkeletonGrid(mode)
                        error != null -> ErrorState(error!!, volume)
                        rows.isEmpty() -> EmptyState()
                        mode == ViewMode.Grid -> LazyVerticalGrid(
                            columns = GridCells.Fixed(columns),
                            state = gridState,
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            modifier = Modifier.fillMaxSize(),
                        ) {
                            items(rows.size) { index ->
                                GridCell(
                                    row = rows[index],
                                    focused = zone == Zone.Content && selected == index,
                                    stat = stats[rows[index].path],
                                    thumbs = settings.current.value.thumbnails,
                                    quality = settings.current.value.thumbnailQuality,
                                    marked = rows[index].path in marked,
                                    cut = rows[index].path in cutPaths,
                                )
                            }
                        }
                        else -> LazyColumnRows(
                            rows = rows,
                            selected = selected,
                            focused = zone == Zone.Content,
                            state = listState,
                            dateFormat = dateFormat,
                            stats = stats,
                            thumbs = settings.current.value.thumbnails,
                            quality = settings.current.value.thumbnailQuality,
                            marked = marked,
                            cutPaths = cutPaths,
                        )
                    }
                }
            }

            val barMessage = banner ?: if (selectMode) {
                "SELECT MODE · ${marked.size} marked · OK marks or unmarks · BACK leaves select mode"
            } else null
            barMessage?.let {
                InfoBanner(it)
                Spacer(Modifier.height(6.dp))
            }
            ActionBar(
                items = barItems,
                index = barIndex,
                focused = zone == Zone.Bar,
                onTap = { tapped ->
                    barIndex = tapped
                    zone = Zone.Bar
                    runBarAction(tapped)
                },
            )
            Hairline()
            StatusStrip(
                rows = rows,
                selected = rows.getOrNull(selected),
                selectedStat = rows.getOrNull(selected)?.let { stats[it.path] },
                loading = loading,
                nativeMs = nativeMs,
                wallMs = wallMs,
                readOnly = volume?.readOnly == true,
                showTimings = settings.current.value.showTimings,
            )
        }

        if (showSettings) {
            SettingsScreen(
                store = settings,
                onClose = {
                    showSettings = false
                    syncFromSettings()
                },
            )
        }

        detailsFor?.let { row ->
            FileInfoPanel(path = row.path, name = row.name) { detailsFor = null }
        }

        if (confirmExit) {
            ExitOverlay(
                choice = exitChoice,
                onStay = { confirmExit = false },
                onExit = onExit,
            )
        }

        confirmDelete?.let { pending ->
            DeleteOverlay(
                count = pending.size,
                firstName = pending.firstOrNull()?.name.orEmpty(),
                choice = deleteChoice,
            )
        }

        opState?.let { OperationOverlay(it) }

        photoSet?.let { gallery ->
            ImageViewer(
                images = gallery,
                startIndex = photoStart,
                token = sessionToken,
                maxDim = settings.current.value.photoMaxDim,
                platformJpeg = settings.current.value.platformJpeg,
                onClose = { photoSet = null },
            )
        }

        playingFile?.let { file ->
            VideoPlayer(
                file = file,
                onClose = { playingFile = null },
                token = sessionToken,
                resumeVideos = settings.current.value.resumeVideo,
            )
        }

        pdfFile?.let { file ->
            PdfViewer(file = file, onClose = { pdfFile = null })
        }

        textFile?.let { file ->
            TextViewer(file = file, onClose = { textFile = null })
        }

        infoFor?.let { row ->
            FileInfoPanel(path = row.path, name = row.name) { infoFor = null }
        }
    }
}

@Composable
private fun TopBar(crumbs: String, subtitle: String) {
    Row(
        Modifier.fillMaxWidth().height(52.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(4.dp).height(30.dp).background(Vault.Accent))
        Spacer(Modifier.width(14.dp))
        BasicText(
            crumbs,
            Modifier.weight(1f).padding(end = 24.dp),
            style = VaultType.Title.copy(color = Vault.TextPrimary),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        MicroLabel(subtitle)
    }
}

@Composable
private fun GridCell(
    row: FileRow,
    focused: Boolean,
    stat: StatInfo?,
    thumbs: Boolean,
    quality: Int,
    marked: Boolean = false,
    cut: Boolean = false,
) {
    FocusFrame(focused, Modifier.height(202.dp).fillMaxWidth().alpha(if (cut) 0.45f else 1f)) {
        Column(Modifier.fillMaxSize()) {
            // The preview owns the top of the cell: a folder of photos is scanned
            // by picture, not by filename, on a 10-foot screen.
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(108.dp)
                    .background(Vault.SurfaceSunken),
                contentAlignment = Alignment.Center,
            ) {
                if (row.cls == "image" || row.cls == "video") {
                    FileThumb(
                        path = row.path,
                        cls = row.cls,
                        enabled = thumbs,
                        quality = quality,
                        focused = focused,
                        modifier = Modifier.fillMaxSize(),
                    )
                } else {
                    Glyph(
                        row.cls,
                        Modifier.size(34.dp),
                        tint = if (focused) Vault.Accent else Vault.TextSecondary,
                    )
                }
                if (marked) {
                    Box(Modifier.align(Alignment.TopEnd).padding(6.dp)) { MarkBadge() }
                }
            }
            Column(Modifier.weight(1f).padding(horizontal = 12.dp, vertical = 9.dp)) {
                BasicText(
                    row.name,
                    style = VaultType.Body.copy(color = Vault.TextPrimary),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.weight(1f))
                val size = stat?.size ?: if (row.metaLoaded) row.size else null
                BasicText(
                    if (row.isDir || size == null) row.classLabel
                    else "${row.classLabel}  ·  ${bytes(size)}",
                    style = VaultType.Micro.copy(color = Vault.TextMuted, letterSpacing = 0.6.sp),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun LazyColumnRows(
    rows: List<FileRow>,
    selected: Int,
    focused: Boolean,
    state: androidx.compose.foundation.lazy.LazyListState,
    dateFormat: SimpleDateFormat,
    stats: Map<String, StatInfo>,
    thumbs: Boolean,
    quality: Int,
    marked: Set<String> = emptySet(),
    cutPaths: Set<String> = emptySet(),
) {
    androidx.compose.foundation.lazy.LazyColumn(
        state = state,
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        items(rows.size) { index ->
            val row = rows[index]
            val isFocused = focused && selected == index
            Row(
                Modifier
                    .fillMaxWidth()
                    .height(42.dp)
                    .alpha(if (row.path in cutPaths) 0.45f else 1f)
                    .clip(RoundedCornerShape(2.dp))
                    .background(
                        when {
                            isFocused -> Vault.SurfaceRaised
                            row.path in marked -> Vault.Surface
                            else -> Color.Transparent
                        },
                    )
                    .border(
                        width = if (isFocused) 2.dp else 0.dp,
                        color = if (isFocused) Vault.Accent else Color.Transparent,
                        shape = RoundedCornerShape(2.dp),
                    )
                    .padding(horizontal = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (row.path in marked) {
                    MarkBadge(18.dp)
                    Spacer(Modifier.width(8.dp))
                }
                if (row.cls == "image" || row.cls == "video") {
                    Box(
                        Modifier
                            .width(46.dp)
                            .height(30.dp)
                            .clip(RoundedCornerShape(2.dp))
                            .background(Vault.SurfaceSunken),
                        contentAlignment = Alignment.Center,
                    ) {
                        FileThumb(
                            path = row.path,
                            cls = row.cls,
                            enabled = thumbs,
                            quality = quality,
                            focused = isFocused,
                            modifier = Modifier.fillMaxSize(),
                        )
                    }
                } else {
                    Glyph(
                        row.cls,
                        Modifier.size(18.dp),
                        tint = if (isFocused) Vault.Accent else Vault.TextSecondary,
                    )
                }
                Spacer(Modifier.width(12.dp))
                BasicText(
                    row.name,
                    Modifier.weight(1f),
                    style = VaultType.Body.copy(color = Vault.TextPrimary),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                BasicText(
                    row.classLabel.uppercase(),
                    Modifier.width(112.dp),
                    style = VaultType.Micro.copy(color = Vault.TextMuted, letterSpacing = 0.9.sp),
                    maxLines = 1,
                )
                val size = stats[row.path]?.size ?: if (row.metaLoaded) row.size else null
                val modified = stats[row.path]?.modified ?: row.modified
                BasicText(
                    when {
                        row.isDir -> "—"
                        size != null -> bytes(size)
                        else -> ""
                    },
                    Modifier.width(96.dp),
                    style = VaultType.Meta.copy(
                        color = Vault.TextSecondary,
                        textAlign = androidx.compose.ui.text.style.TextAlign.End,
                    ),
                    maxLines = 1,
                )
                BasicText(
                    modified?.let { dateFormat.format(Date(it)) } ?: "—",
                    Modifier.width(150.dp),
                    style = VaultType.Meta.copy(
                        color = Vault.TextMuted,
                        textAlign = androidx.compose.ui.text.style.TextAlign.End,
                    ),
                    maxLines = 1,
                )
            }
        }
    }
}

@Composable
private fun SkeletonGrid(mode: ViewMode) {
    Column(Modifier.fillMaxSize()) {
        repeat(if (mode == ViewMode.Grid) 6 else 10) {
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(if (mode == ViewMode.Grid) 64.dp else 38.dp)
                    .padding(vertical = 4.dp)
                    .background(Vault.Surface),
            )
            Spacer(Modifier.height(6.dp))
        }
    }
}

@Composable
private fun EmptyState() {
    Column(Modifier.fillMaxSize().padding(top = 24.dp)) {
        BasicText("Nothing in here.", style = VaultType.Title.copy(color = Vault.TextPrimary))
        Spacer(Modifier.height(8.dp))
        BasicText(
            "This folder is empty. Press BACK to go up.",
            style = VaultType.Body.copy(color = Vault.TextSecondary),
        )
    }
}

@Composable
private fun ErrorState(error: LoadError, volume: VolumeInfo?) {
    val title = when (error.code) {
        "not_found" -> "This folder is gone"
        "permission_denied" -> "Android blocked this folder"
        "not_a_directory" -> "That is not a folder"
        else -> "Can't read this folder"
    }
    val detail = when (error.code) {
        "not_found" ->
            if (volume?.removable == true) "The drive may have been removed. Reconnect it and press MENU → Rescan."
            else "It was moved or deleted while you were looking at it."
        "permission_denied" ->
            "Vaultline needs all-files access for this location. Open setup from the home screen."
        else -> error.message
    }
    Column(Modifier.fillMaxSize().padding(top = 24.dp)) {
        BasicText(title, style = VaultType.Title.copy(color = Vault.TextPrimary))
        Spacer(Modifier.height(10.dp))
        BasicText(
            detail,
            style = VaultType.Body.copy(color = Vault.TextSecondary),
            modifier = Modifier.fillMaxWidth(0.8f),
        )
        Spacer(Modifier.height(18.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            BasicText("MENU", style = VaultType.Micro.copy(color = Vault.Accent, letterSpacing = 1.6.sp))
            Spacer(Modifier.width(8.dp))
            BasicText("rescan or change storage", style = VaultType.Meta.copy(color = Vault.TextMuted))
        }
    }
}

@Composable
private fun StatusStrip(
    rows: List<FileRow>,
    selected: FileRow?,
    selectedStat: StatInfo?,
    loading: Boolean,
    nativeMs: Int,
    wallMs: Int,
    readOnly: Boolean,
    showTimings: Boolean,
) {
    val facts = when {
        loading -> "Reading folder…"
        selected != null -> buildString {
            append(selected.classLabel.uppercase())
            val size = selectedStat?.size ?: if (selected.metaLoaded) selected.size else null
            if (!selected.isDir && size != null) append("  ·  ${bytes(size)}")
            append("  ·  ")
            append(selected.name)
        }
        rows.isNotEmpty() -> "${rows.size} items"
        else -> ""
    }

    Row(
        Modifier.fillMaxWidth().height(48.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        BasicText(
            facts,
            Modifier.weight(1f),
            style = VaultType.Meta.copy(color = Vault.TextSecondary),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (readOnly) {
            MicroLabel("READ-ONLY DRIVE", color = Vault.AccentDim)
            Spacer(Modifier.width(18.dp))
        }
        if (showTimings && !loading && rows.isNotEmpty()) {
            BasicText(
                "core ${nativeMs}ms · ${wallMs}ms",
                style = VaultType.Mono.copy(color = Vault.TextMuted.copy(alpha = 0.8f)),
                maxLines = 1,
            )
            Spacer(Modifier.width(16.dp))
        }
        MicroLabel("OK OPEN   ▼ ACTIONS   BACK")
    }
}

@Composable
private fun DetailsOverlay(row: FileRow, dateFormat: SimpleDateFormat, onClose: () -> Unit) {
    Box(Modifier.fillMaxSize().background(Color(0xB3000000))) {
        Column(
            Modifier
                .align(Alignment.BottomCenter)
                .padding(bottom = 56.dp)
                .fillMaxWidth(0.72f)
                .background(Vault.Surface)
                .border(1.dp, Vault.Hairline)
                .padding(24.dp),
        ) {
            MicroLabel("DETAILS", color = Vault.Accent)
            Spacer(Modifier.height(10.dp))
            BasicText(
                row.name,
                style = VaultType.Title.copy(color = Vault.TextPrimary),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.height(16.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(48.dp)) {
                FactColumn("TYPE", row.classLabel)
                FactColumn("SIZE", if (row.isDir) "—" else bytes(row.size))
                FactColumn("MODIFIED", row.modified?.let { dateFormat.format(Date(it)) } ?: "Unknown")
            }
            Spacer(Modifier.height(18.dp))
            BasicText(
                row.path,
                style = VaultType.Mono.copy(color = Vault.TextMuted),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun ExitOverlay(choice: Int, onStay: () -> Unit, onExit: () -> Unit) {
    Box(Modifier.fillMaxSize().background(Color(0xCC000000))) {
        Column(
            Modifier
                .align(Alignment.Center)
                .width(520.dp)
                .background(Vault.Surface)
                .border(1.dp, Vault.Hairline)
                .padding(26.dp),
        ) {
            BasicText("Leave Vaultline?", style = VaultType.Title.copy(color = Vault.TextPrimary))
            Spacer(Modifier.height(8.dp))
            BasicText(
                "You are at the top of this storage volume.",
                style = VaultType.Body.copy(color = Vault.TextSecondary),
            )
            Spacer(Modifier.height(20.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                ExitChoice("Stay", selected = choice == 0, onStay)
                ExitChoice("Exit app", selected = choice == 1, onExit)
            }
        }
    }
}

@Composable
private fun ExitChoice(label: String, selected: Boolean, onClick: () -> Unit) {
    Box(
        Modifier
            .width(180.dp)
            .height(56.dp)
            .clip(RoundedCornerShape(2.dp))
            .background(if (selected) Vault.SurfaceRaised else Color.Transparent)
            .border(
                if (selected) 2.dp else 1.dp,
                if (selected) Vault.Accent else Vault.Hairline,
                RoundedCornerShape(2.dp),
            ),
        contentAlignment = Alignment.Center,
    ) {
        BasicText(
            label,
            style = VaultType.Body.copy(color = if (selected) Vault.TextPrimary else Vault.TextSecondary),
        )
    }
}

private fun breadcrumb(volume: VolumeInfo?, path: String): String {
    if (volume == null) return "Vaultline"
    val relative = path.removePrefix(volume.path).trim('/')
    return if (relative.isEmpty()) volume.label
    else "${volume.label}  ›  " + relative.split('/').joinToString("  ›  ")
}

private fun classLabel(cls: String): String = when (cls) {
    "folder" -> "Folder"
    "image" -> "Image"
    "video" -> "Video"
    "audio" -> "Audio"
    "document" -> "Document"
    "archive" -> "Archive"
    "apk" -> "App package"
    "font" -> "Font"
    else -> "File"
}

private fun bytes(value: Long): String =
    runCatching { NativeBridge.formatBytes(value) }.getOrDefault("$value B")

private fun parseStats(json: String): Map<String, StatInfo> = try {
    val array = JSONArray(json)
    val out = HashMap<String, StatInfo>(array.length())
    for (i in 0 until array.length()) {
        val o = array.getJSONObject(i)
        // Android's org.json returns the literal "null" from optString for JSON null.
        if (!o.has("error") || o.isNull("error")) {
            out[o.optString("path")] = StatInfo(
                size = o.optLong("size"),
                modified = if (o.isNull("modified")) null else o.optLong("modified"),
            )
        }
    }
    out
} catch (t: Throwable) {
    emptyMap()
}

private fun parseListing(json: String?): Triple<List<FileRow>, LoadError?, Int> {
    if (json == null) {
        return Triple(emptyList(), LoadError("ffi", "The native core did not answer."), 0)
    }
    return try {
        val obj = JSONObject(json)
        val nativeMs = obj.optInt("took_ms", 0)
        val code = obj.optString("error", "")
        if (code.isNotEmpty()) {
            return Triple(
                emptyList(),
                LoadError(code, obj.optString("message", "Unreadable folder.")),
                0,
            )
        }
        val array = obj.optJSONArray("entries") ?: JSONArray()
        val parent = obj.optString("path").trimEnd('/')
        val out = ArrayList<FileRow>(array.length())
        for (i in 0 until array.length()) {
            val e = array.getJSONObject(i)
            val name = e.optString("name")
            val cls = e.optString("class", "other")
            out += FileRow(
                name = name,
                path = "$parent/$name",
                kind = e.optString("kind"),
                size = e.optLong("size"),
                modified = if (e.isNull("modified")) null else e.optLong("modified"),
                cls = cls,
                classLabel = classLabel(cls),
                metaLoaded = e.optBoolean("meta", false),
            )
        }
        Triple(out, null, nativeMs)
    } catch (t: Throwable) {
        Triple(emptyList(), LoadError("parse", "The core sent a listing the shell could not read."), 0)
    }
}
