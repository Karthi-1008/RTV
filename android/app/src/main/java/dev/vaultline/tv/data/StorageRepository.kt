package dev.vaultline.tv.data

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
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

    fun volumes(): List<VolumeInfo> {
        val manager = context.getSystemService(StorageManager::class.java) ?: return emptyList()
        val result = ArrayList<VolumeInfo>()

        for (volume in manager.storageVolumes) {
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
                label = if (volume.isPrimary) {
                    "Internal storage"
                } else {
                    runCatching { volume.getDescription(context) }.getOrNull() ?: "USB drive"
                },
                path = path,
                fsType = fsType,
                removable = volume.isRemovable,
                primary = volume.isPrimary,
                total = total,
                free = free,
                readOnly = !canWriteDirectory(path),
            )
        }

        return result.sortedWith(compareBy({ !it.primary }, { it.label.lowercase() }))
    }

    /**
     * `File.canWrite()` can lie for FUSE mounts, so ask the kernel directly with
     * access(W_OK). A kernel-mounted NTFS volume reports EROFS and this is how
     * the UI knows to hide write actions instead of failing them later.
     */
    private fun canWriteDirectory(path: String): Boolean = try {
        Os.access(path, OsConstants.W_OK)
        true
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
