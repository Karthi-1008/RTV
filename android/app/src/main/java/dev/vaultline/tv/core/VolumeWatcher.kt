package dev.vaultline.tv.core

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbManager
import android.os.Build
import android.os.storage.StorageManager
import android.os.storage.StorageVolume
import androidx.core.content.ContextCompat
import dev.vaultline.tv.data.StorageRepository
import dev.vaultline.tv.data.VolumeInfo
import dev.vaultline.tv.data.VolumeState
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/**
 * Notices drives the moment they appear or disappear, instead of reading the
 * volume list once at start-up.
 *
 * Three independent signals feed one debounced scan, so a missed broadcast on
 * one TV firmware does not mean a missed stick:
 *  1. `StorageVolumeCallback` (API 30), the storage service's own state changes;
 *  2. the `ACTION_MEDIA_*` broadcasts and `USB_DEVICE_ATTACHED/DETACHED`;
 *  3. a 4 s safety poll that compares a cheap fingerprint
 *     ([StorageRepository.signature]) and only scans when it changed.
 *
 * A USB attach also starts a 15 s burst of 0.5 s checks: Android takes a few
 * seconds to mount a stick, and the rail should show it ("waiting",
 * "checking", then the real drive) the whole time rather than appear late.
 *
 * Updates arrive on [updates]; [start] takes the list the shell already loaded
 * so the first scan does not announce every drive as new.
 */
class VolumeWatcher(context: Context, private val repo: StorageRepository) {

    data class Update(
        /** Full, current list. */
        val volumes: List<VolumeInfo>,
        /** Drives that just became browsable (not the internal volume). */
        val ready: List<VolumeInfo>,
        /** Drives that disappeared (placeholders for "waiting" devices excluded). */
        val removed: List<VolumeInfo>,
        /** Drives that appeared or changed into a state that cannot be browsed. */
        val problem: List<VolumeInfo>,
    )

    private val app = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val kicks = Channel<Unit>(Channel.CONFLATED)
    private val forceNext = AtomicBoolean(false)
    private val mutableUpdates = MutableSharedFlow<Update>(extraBufferCapacity = 16)

    val updates: SharedFlow<Update> = mutableUpdates

    @Volatile
    private var last: List<VolumeInfo> = emptyList()

    @Volatile
    private var lastSignature: String = ""

    private var receiver: BroadcastReceiver? = null
    private var callback: StorageManager.StorageVolumeCallback? = null
    private var burst: Job? = null
    private var started = false

    fun start(initial: List<VolumeInfo>) {
        if (started) return
        started = true
        last = initial
        lastSignature = runCatching { repo.signature() }.getOrDefault("")

        registerBroadcasts()
        registerStorageCallback()

        scope.launch {
            // collectLatest restarts on every kick: the delay is the debounce.
            kicks.receiveAsFlow().collectLatest {
                delay(DEBOUNCE_MS)
                scan(forceNext.getAndSet(false))
            }
        }
        scope.launch {
            while (isActive) {
                delay(IDLE_POLL_MS)
                kick()
            }
        }
    }

    /** Ask for a rescan. [force] also refreshes free/total space (after a paste). */
    fun kick(force: Boolean = false) {
        if (force) forceNext.set(true)
        kicks.trySend(Unit)
    }

    fun stop() {
        receiver?.let { runCatching { app.unregisterReceiver(it) } }
        receiver = null
        callback?.let { cb ->
            runCatching { app.getSystemService(StorageManager::class.java)?.unregisterStorageVolumeCallback(cb) }
        }
        callback = null
        scope.cancel()
    }

    private fun startBurst() {
        burst?.cancel()
        burst = scope.launch {
            repeat(BURST_TICKS) {
                delay(BURST_INTERVAL_MS)
                kick()
            }
        }
    }

    private fun registerBroadcasts() {
        val handler = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) {
                when (intent?.action) {
                    UsbManager.ACTION_USB_DEVICE_ATTACHED -> {
                        startBurst()
                        kick()
                    }
                    Intent.ACTION_MEDIA_MOUNTED,
                    Intent.ACTION_MEDIA_CHECKING -> {
                        startBurst()
                        kick(force = true)
                    }
                    else -> kick(force = true)
                }
            }
        }
        val media = IntentFilter().apply {
            addAction(Intent.ACTION_MEDIA_MOUNTED)
            addAction(Intent.ACTION_MEDIA_UNMOUNTED)
            addAction(Intent.ACTION_MEDIA_EJECT)
            addAction(Intent.ACTION_MEDIA_REMOVED)
            addAction(Intent.ACTION_MEDIA_BAD_REMOVAL)
            addAction(Intent.ACTION_MEDIA_CHECKING)
            addAction(Intent.ACTION_MEDIA_NOFS)
            addAction(Intent.ACTION_MEDIA_UNMOUNTABLE)
            addDataScheme("file")
        }
        val usb = IntentFilter().apply {
            addAction(UsbManager.ACTION_USB_DEVICE_ATTACHED)
            addAction(UsbManager.ACTION_USB_DEVICE_DETACHED)
        }
        // The system sends these, not this app, so the receiver must be exported.
        runCatching { ContextCompat.registerReceiver(app, handler, media, ContextCompat.RECEIVER_EXPORTED) }
        runCatching { ContextCompat.registerReceiver(app, handler, usb, ContextCompat.RECEIVER_EXPORTED) }
        receiver = handler
    }

    private fun registerStorageCallback() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val manager = app.getSystemService(StorageManager::class.java) ?: return
        val cb = object : StorageManager.StorageVolumeCallback() {
            override fun onStateChanged(volume: StorageVolume) {
                if (volume.state == android.os.Environment.MEDIA_MOUNTED) startBurst()
                kick(force = true)
            }
        }
        runCatching { manager.registerStorageVolumeCallback(app.mainExecutor, cb) }
            .onSuccess { callback = cb }
    }

    private fun scan(force: Boolean) {
        val signature = runCatching { repo.signature() }.getOrDefault("")
        if (!force && signature == lastSignature) return
        val fresh = runCatching { repo.volumes() }.getOrNull() ?: return
        lastSignature = signature
        val previous = last
        if (fresh == previous) return
        last = fresh

        val previousById = previous.associateBy { it.id }
        val freshIds = fresh.mapTo(HashSet()) { it.id }

        val ready = fresh.filter { now ->
            !now.primary && now.usable && previousById[now.id]?.usable != true
        }
        val removed = previous.filter { gone ->
            gone.id !in freshIds && gone.state != VolumeState.Waiting
        }
        val problem = fresh.filter { now ->
            !now.usable && !now.primary && previousById[now.id]?.state != now.state
        }
        mutableUpdates.tryEmit(Update(fresh, ready, removed, problem))
    }

    private companion object {
        const val DEBOUNCE_MS = 150L
        const val IDLE_POLL_MS = 4_000L
        const val BURST_INTERVAL_MS = 500L
        const val BURST_TICKS = 30
    }
}
