package dev.vaultline.tv.data

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.storage.StorageManager
import android.provider.Settings
import android.system.Os
import android.system.OsConstants
import dev.vaultline.core.NativeBridge
import java.io.File

/**
 * Volumes as Android sees them (Tier 1). Real paths under /storage are used so
 * the Rust core can read them with plain std::fs at native speed instead of
 * going through a DocumentProvider.
 */
class StorageRepository(private val context: Context) {

    fun hasAllFiles(): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            context.checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE) ==
                PackageManager.PERMISSION_GRANTED
        }

    /**
     * Every drive Android knows about, in any state. A stick the kernel cannot
     * mount (exFAT, ext4 on this TV) is listed with a reason instead of being
     * hidden, and a USB mass-storage device that has not been mounted *yet* is
     * listed as "waiting", so plugging a stick in is visible immediately.
     */
    fun volumes(): List<VolumeInfo> {
        val manager = context.getSystemService(StorageManager::class.java) ?: return emptyList()
        val result = ArrayList<VolumeInfo>()
        var removableSeen = 0

        for (volume in manager.storageVolumes) {
            val state = volume.state ?: Environment.MEDIA_UNKNOWN
            if (state == Environment.MEDIA_REMOVED || state == Environment.MEDIA_BAD_REMOVAL) continue
            val removable = !volume.isPrimary && volume.isRemovable
            if (removable) removableSeen += 1

            val label = if (volume.isPrimary) {
                "Internal storage"
            } else {
                runCatching { volume.getDescription(context) }.getOrNull()?.takeIf { it.isNotBlank() }
                    ?: "USB drive"
            }

            val mounted = state == Environment.MEDIA_MOUNTED || state == Environment.MEDIA_MOUNTED_READ_ONLY
            if (!mounted) {
                if (!removable) continue
                val (pending, note) = when (state) {
                    Environment.MEDIA_CHECKING -> VolumeState.Checking to "Android is checking this drive."
                    Environment.MEDIA_EJECTING -> VolumeState.Ejecting to "This drive is being ejected."
                    Environment.MEDIA_NOFS, Environment.MEDIA_UNMOUNTABLE ->
                        VolumeState.Unsupported to
                            "This TV cannot read the drive's filesystem. FAT32 and NTFS usually work; exFAT and ext4 may not."
                    else -> VolumeState.Unmounted to "This drive is not mounted. Unplug it and plug it in again."
                }
                result += VolumeInfo(
                    id = volume.uuid ?: "unmounted:$label:$state",
                    label = label,
                    path = "",
                    fsType = "",
                    removable = true,
                    primary = false,
                    total = 0L,
                    free = 0L,
                    readOnly = true,
                    state = pending,
                    note = note,
                    usb = true,
                )
                continue
            }

            val dir: File = (if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                volume.directory
            } else if (volume.isPrimary) {
                Environment.getExternalStorageDirectory()
            } else {
                null
            }) ?: continue
            if (!dir.exists()) continue

            val path = dir.absolutePath
            // The primary volume is always FUSE over /data; /proc/mounts would
            // report the container's filesystem, which is misleading.
            val fsType = if (volume.isPrimary) {
                ""
            } else {
                runCatching { NativeBridge.volumeFsType(path) }.getOrDefault("")
            }
            val total: Long
            val free: Long
            try {
                val stat = android.os.StatFs(path)
                total = stat.blockCountLong * stat.blockSizeLong
                free = stat.availableBlocksLong * stat.blockSizeLong
            } catch (t: Throwable) {
                continue
            }

            result += VolumeInfo(
                id = volume.uuid ?: path,
                label = label,
                path = path,
                fsType = fsType,
                removable = volume.isRemovable,
                primary = volume.isPrimary,
                total = total,
                free = free,
                readOnly = state == Environment.MEDIA_MOUNTED_READ_ONLY ||
                    !canWriteDirectory(path) ||
                    runCatching { NativeBridge.volumeReadOnly(path) }.getOrDefault(false),
                usb = removable,
            )
        }

        // USB mass-storage devices the storage service has not produced a volume
        // for (yet). Matching is by count: more drives on the bus than removable
        // volumes means the difference is still waiting or cannot be mounted.
        val usbDrives = usbMassStorage()
        val missing = usbDrives.size - removableSeen
        if (missing > 0) {
            for (drive in usbDrives.takeLast(missing)) {
                result += VolumeInfo(
                    id = "usb:${drive.id}",
                    label = drive.label,
                    path = "",
                    fsType = "",
                    removable = true,
                    primary = false,
                    total = 0L,
                    free = 0L,
                    readOnly = true,
                    state = VolumeState.Waiting,
                    note = "Android has not mounted this device. Give it a few seconds; if it stays, the drive has no readable filesystem or is an empty card reader.",
                    usb = true,
                )
            }
        }

        // Two sticks with the same name must stay tellable apart in the rail.
        val seen = HashMap<String, Int>()
        val named = result.map { info ->
            val n = (seen[info.label] ?: 0) + 1
            seen[info.label] = n
            if (n > 1) info.copy(label = "${info.label} $n") else info
        }
        return named.sortedWith(compareBy({ !it.primary }, { it.label.lowercase() }))
    }

    /**
     * Cheap fingerprint of "which drives exist and in what state", so a poll
     * only does the full scan (statfs, /proc/mounts) when something changed.
     */
    fun signature(): String {
        val manager = context.getSystemService(StorageManager::class.java) ?: return ""
        val storage = manager.storageVolumes.joinToString("|") { "${it.uuid}:${it.state}" }
        return "$storage#${usbMassStorage().size}"
    }

    private data class UsbDrive(val id: String, val label: String)

    private fun usbMassStorage(): List<UsbDrive> {
        val usb = context.getSystemService(Context.USB_SERVICE) as? UsbManager ?: return emptyList()
        return runCatching {
            usb.deviceList.values
                .filter { device ->
                    (0 until device.interfaceCount).any {
                        device.getInterface(it).interfaceClass == UsbConstants.USB_CLASS_MASS_STORAGE
                    }
                }
                .sortedBy { it.deviceName }
                .map { device ->
                    // Names need USB permission on newer Android; fall back quietly.
                    val name = runCatching {
                        listOfNotNull(device.manufacturerName, device.productName).joinToString(" ").trim()
                    }.getOrNull().orEmpty()
                    UsbDrive(device.deviceName, name.ifEmpty { "USB storage device" })
                }
        }.getOrDefault(emptyList())
    }

    /**
     * `File.canWrite()` can lie for FUSE mounts, so ask the kernel directly with
     * access(W_OK). A kernel-mounted NTFS volume reports EROFS and this is how
     * the UI knows to hide write actions instead of failing them later.
     */
    private fun canWriteDirectory(path: String): Boolean = try {
        Os.access(path, OsConstants.W_OK)
    } catch (t: Throwable) {
        false
    }

    /** Returns true when a settings screen was actually opened. */
    fun openAllFilesSettings(): Boolean {
        val pkg = context.packageName
        val candidates = listOf(
            Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$pkg")),
            Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION),
        )
        for (intent in candidates) {
            try {
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                context.startActivity(intent)
                return true
            } catch (t: Throwable) {
                // This TV's Settings app may not implement the screen at all.
            }
        }
        return false
    }
}
