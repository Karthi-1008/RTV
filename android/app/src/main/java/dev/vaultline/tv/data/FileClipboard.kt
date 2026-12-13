package dev.vaultline.tv.data

import androidx.compose.runtime.mutableStateOf

/**
 * The cut/copy clipboard. One snapshot for the whole app, kept in a Compose
 * state so the PASTE button and the dimmed "cut" rows update without listeners.
 *
 * It stores paths, not bytes: nothing is read or moved until PASTE, which is
 * why cutting a 7 GB folder is instant and why a cut that is never pasted
 * changes nothing on disk.
 */
object FileClipboard {
    enum class Mode { Copy, Cut }

    data class Item(val path: String, val name: String, val isDir: Boolean)

    data class Snapshot(
        val mode: Mode,
        val items: List<Item>,
        /** Root of the volume the items came from, to tell a move from a copy. */
        val sourceVolume: String,
    )

    val current = mutableStateOf<Snapshot?>(null)

    fun set(mode: Mode, items: List<Item>, sourceVolume: String) {
        current.value = if (items.isEmpty()) null else Snapshot(mode, items, sourceVolume)
    }

    fun clear() {
        current.value = null
    }

    /** Paths that are waiting to be moved, for dimming them in the browser. */
    fun cutPaths(): Set<String> {
        val snapshot = current.value ?: return emptySet()
        return if (snapshot.mode == Mode.Cut) snapshot.items.mapTo(HashSet()) { it.path } else emptySet()
    }
}
