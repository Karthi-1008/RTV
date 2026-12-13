package dev.vaultline.tv.core

import android.os.StatFs
import android.os.SystemClock
import dev.vaultline.core.NativeBridge
import dev.vaultline.tv.data.FileClipboard
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * Copy, move and delete, driven from here and executed by Rust one bounded
 * step at a time (`NativeBridge.ops*`).
 *
 * Because every native call is a chunk (4 MB of a file, or 400 entries of a
 * delete), this loop is where progress comes from and where a cancel lands:
 * [CancelToken] is checked between any two chunks, and a copy that is stopped
 * or fails removes what it started, so a half-pasted folder is never left
 * behind. Nothing is ever overwritten: Rust picks `name (1).ext` for clashes.
 *
 * Everything runs on `Dispatchers.IO`; callers get progress callbacks on that
 * thread and may write Compose state from them.
 */
object FileOps {
    const val CHUNK_BYTES = 4 * 1024 * 1024
    private const val DELETE_BATCH = 400
    private const val PROGRESS_EVERY_MS = 120L

    /** Set `cancelled` from any thread; the running operation stops at the next chunk. */
    class CancelToken {
        @Volatile
        var cancelled: Boolean = false
    }

    data class Progress(
        val title: String,
        val name: String,
        val doneBytes: Long,
        val totalBytes: Long,
        val doneItems: Int,
        val totalItems: Int,
        val startedAt: Long,
        val now: Long,
    ) {
        /** 0..1, by bytes when there are bytes, otherwise by items. */
        val fraction: Float
            get() = when {
                totalBytes > 0 -> (doneBytes.toDouble() / totalBytes).toFloat()
                totalItems > 0 -> doneItems.toFloat() / totalItems
                else -> 0f
            }.coerceIn(0f, 1f)

        val bytesPerSecond: Long
            get() {
                val seconds = (now - startedAt) / 1000.0
                return if (seconds < 0.5 || doneBytes <= 0) 0L else (doneBytes / seconds).toLong()
            }
    }

    data class Outcome(
        val ok: Boolean,
        val cancelled: Boolean,
        val message: String,
        val items: Int,
    )

    private class OpFailure(val code: String, message: String) : Exception(message)
    private class Cancelled : Exception()

    // --- paste ---------------------------------------------------------------

    /**
     * Pastes [clip] into [destDir].
     *
     * [sameVolume] lets a cut finish as an instant rename; if the kernel says the
     * paths are on different mounts it falls back to copy-then-delete.
     * [destRemovable] flushes every finished file to the device so the drive is
     * safe to pull afterwards.
     */
    suspend fun paste(
        clip: FileClipboard.Snapshot,
        destDir: String,
        destRemovable: Boolean,
        sameVolume: Boolean,
        token: CancelToken,
        onProgress: (Progress) -> Unit,
    ): Outcome = withContext(Dispatchers.IO) {
        val started = SystemClock.elapsedRealtime()
        val startedRoots = ArrayList<String>()
        try {
            doPaste(clip, destDir, destRemovable, sameVolume, token, started, onProgress, startedRoots)
        } catch (e: Cancelled) {
            rollback(startedRoots)
            Outcome(false, true, "Cancelled. Nothing was left half-copied.", 0)
        } catch (e: OpFailure) {
            rollback(startedRoots)
            Outcome(false, false, friendly(e.code, e.message.orEmpty()), 0)
        } catch (e: CancellationException) {
            rollback(startedRoots)
            throw e
        } catch (t: Throwable) {
            rollback(startedRoots)
            Outcome(false, false, "The operation stopped unexpectedly. Nothing was changed on the source.", 0)
        }
    }

    private suspend fun doPaste(
        clip: FileClipboard.Snapshot,
        destDir: String,
        destRemovable: Boolean,
        sameVolume: Boolean,
        token: CancelToken,
        started: Long,
        onProgress: (Progress) -> Unit,
        startedRoots: MutableList<String>,
    ): Outcome {
        val cut = clip.mode == FileClipboard.Mode.Cut
        var remaining = clip.items.map { it.path }
        val title = if (cut) "Moving" else "Copying"

        // Same drive + cut: a rename is instant and needs no free space.
        if (cut && sameVolume) {
            val top = plan(remaining, destDir, shallow = true)
            val moved = HashSet<String>()
            val entries = top.getJSONArray("items")
            for (i in 0 until entries.length()) {
                checkStop(token)
                val item = entries.getJSONObject(i)
                if (!item.getBoolean("top")) continue
                val answer = JSONObject(NativeBridge.opsRename(item.getString("src"), item.getString("dst")))
                if (answer.has("error")) {
                    if (answer.getString("error") == "cross_device") break
                    throw OpFailure(answer.getString("error"), answer.optString("message"))
                }
                moved += item.getString("src")
                onProgress(
                    Progress(title, File(item.getString("src")).name, 0, 0, moved.size, remaining.size, started, SystemClock.elapsedRealtime()),
                )
            }
            remaining = remaining.filter { it !in moved }
            if (remaining.isEmpty()) {
                return Outcome(true, false, "Moved ${countText(moved.size)}.", moved.size)
            }
        }

        val plan = plan(remaining, destDir, shallow = false)
        val items = plan.getJSONArray("items")
        val totalBytes = plan.optLong("total_bytes")
        val skipped = plan.optInt("skipped")

        // Fail before copying anything rather than half-way through.
        val free = runCatching { StatFs(destDir).availableBytes }.getOrNull()
        if (free != null && totalBytes > free) {
            throw OpFailure(
                "no_space",
                "Not enough space on the destination: this needs ${size(totalBytes)} and ${size(free)} is free.",
            )
        }

        var doneBytes = 0L
        var lastEmit = 0L
        var doneFiles = 0
        for (index in 0 until items.length()) {
            checkStop(token)
            val item = items.getJSONObject(index)
            val src = item.getString("src")
            val dst = item.getString("dst")
            if (item.getBoolean("top")) startedRoots += dst
            val name = File(src).name

            if (item.getBoolean("dir")) {
                expectOk(NativeBridge.opsMkdir(dst))
            } else {
                var offset = 0L
                while (true) {
                    checkStop(token)
                    val answer = expectOk(
                        NativeBridge.opsCopyChunk(src, dst, offset, CHUNK_BYTES, destRemovable),
                    )
                    val copied = answer.getLong("copied")
                    offset += copied
                    doneBytes += copied
                    val now = SystemClock.elapsedRealtime()
                    if (now - lastEmit >= PROGRESS_EVERY_MS) {
                        lastEmit = now
                        onProgress(Progress(title, name, doneBytes, totalBytes, index, items.length(), started, now))
                    }
                    if (answer.getBoolean("done")) break
                    if (copied == 0L) throw OpFailure("io", "Copying $name stalled.")
                }
                doneFiles += 1
            }
        }
        onProgress(
            Progress(title, "", doneBytes, totalBytes, items.length(), items.length(), started, SystemClock.elapsedRealtime()),
        )

        // The copy is complete and flushed. Only now are the originals removed.
        if (cut) {
            startedRoots.clear() // the copies are good; never roll them back
            try {
                for ((i, path) in remaining.withIndex()) {
                    deleteTree(path, token) { removed ->
                        onProgress(
                            Progress("Removing originals", File(path).name, doneBytes, totalBytes, i, remaining.size, started, SystemClock.elapsedRealtime()),
                        )
                    }
                }
            } catch (e: OpFailure) {
                return Outcome(
                    false,
                    false,
                    "Copied, but the originals could not be removed: ${friendly(e.code, e.message.orEmpty())}",
                    doneFiles,
                )
            } catch (e: Cancelled) {
                return Outcome(false, true, "Copied. Removing the originals was cancelled, so both copies exist.", doneFiles)
            }
        }

        startedRoots.clear()
        val verb = if (cut) "Moved" else "Copied"
        val flushed = if (destRemovable) " Written to the drive." else ""
        val skippedNote = if (skipped > 0) " ${countText(skipped)} (links) skipped." else ""
        return Outcome(
            true,
            false,
            "$verb ${countText(remaining.size)}, ${size(doneBytes)}.$flushed$skippedNote",
            remaining.size,
        )
    }

    // --- delete --------------------------------------------------------------

    suspend fun delete(
        items: List<FileClipboard.Item>,
        token: CancelToken,
        onProgress: (Progress) -> Unit,
    ): Outcome = withContext(Dispatchers.IO) {
        val started = SystemClock.elapsedRealtime()
        var done = 0
        try {
            for ((index, item) in items.withIndex()) {
                deleteTree(item.path, token) {
                    onProgress(Progress("Deleting", item.name, 0, 0, index, items.size, started, SystemClock.elapsedRealtime()))
                }
                done += 1
            }
            onProgress(Progress("Deleting", "", 0, 0, items.size, items.size, started, SystemClock.elapsedRealtime()))
            Outcome(true, false, "Deleted ${countText(done)}.", done)
        } catch (e: Cancelled) {
            Outcome(false, true, "Cancelled. $done of ${items.size} deleted.", done)
        } catch (e: OpFailure) {
            Outcome(false, false, "Deleted $done of ${items.size}. ${friendly(e.code, e.message.orEmpty())}", done)
        } catch (e: CancellationException) {
            throw e
        } catch (t: Throwable) {
            Outcome(false, false, "Deleting stopped unexpectedly after $done of ${items.size}.", done)
        }
    }

    // --- helpers -------------------------------------------------------------

    private suspend fun checkStop(token: CancelToken) {
        if (token.cancelled) throw Cancelled()
        currentCoroutineContext().ensureActive()
    }

    private suspend fun deleteTree(path: String, token: CancelToken, tick: (Int) -> Unit) {
        while (true) {
            checkStop(token)
            val answer = expectOk(NativeBridge.opsDeleteBatch(path, DELETE_BATCH))
            val removed = answer.getInt("removed")
            tick(removed)
            if (answer.getBoolean("done")) return
            if (removed == 0) throw OpFailure("io", "Could not remove ${File(path).name}.")
        }
    }

    /** Removes what a failed or cancelled paste started. Blocking, no suspension points. */
    private fun rollback(roots: List<String>) {
        for (root in roots.asReversed()) {
            runCatching {
                var guard = 0
                while (guard++ < 10_000) {
                    val answer = JSONObject(NativeBridge.opsDeleteBatch(root, 1000))
                    if (answer.has("error") || answer.optBoolean("done")) break
                }
            }
        }
    }

    private fun plan(sources: List<String>, destDir: String, shallow: Boolean): JSONObject =
        expectOk(NativeBridge.opsPlanCopy(sources.toTypedArray(), destDir, shallow))

    private fun expectOk(json: String?): JSONObject {
        if (json == null) throw OpFailure("io", "The native core did not answer.")
        val obj = try {
            JSONObject(json)
        } catch (t: Throwable) {
            throw OpFailure("io", "The native core sent an answer the shell could not read.")
        }
        if (obj.has("error")) throw OpFailure(obj.getString("error"), obj.optString("message"))
        return obj
    }

    private fun friendly(code: String, raw: String): String = when (code) {
        "read_only" ->
            "This drive is read-only. This TV mounts NTFS sticks read-only, so files can be copied from it but not changed on it."
        "no_space" -> raw.ifBlank { "The destination is full." }
        "permission_denied" -> "Android blocked this change. Check all-files access in setup."
        "not_found" -> "A file disappeared while working. The drive may have been removed."
        "into_self" -> "A folder cannot be pasted into itself."
        "too_many" -> "That selection holds too many files for one paste. Paste smaller groups."
        "too_deep" -> "A folder is nested too deeply to copy."
        "exists" -> "A file with that name appeared at the destination."
        "cross_device" -> "The destination is on another drive."
        else -> raw.ifBlank { "The operation failed." }
    }

    private fun countText(n: Int): String = if (n == 1) "1 item" else "$n items"

    private fun size(bytes: Long): String =
        runCatching { NativeBridge.formatBytes(bytes) }.getOrDefault("$bytes B")
}
