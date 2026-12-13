package dev.vaultline.tv.data

enum class ViewMode { Grid, List }

enum class SortKey(val wire: String, val label: String) {
    Name("name", "Name"),
    Size("size", "Size"),
    Modified("modified", "Date"),
    Kind("kind", "Type");

    fun next(): SortKey = when (this) {
        Name -> Size
        Size -> Modified
        Modified -> Kind
        Kind -> Name
    }
}

data class FileRow(
    val name: String,
    val path: String,
    val kind: String,
    val size: Long,
    val modified: Long?,
    val cls: String,
    val classLabel: String,
    val metaLoaded: Boolean,
) {
    val isDir: Boolean get() = kind == "dir"
}

/** Metadata fetched for the visible window after a names-only listing. */
data class StatInfo(val size: Long, val modified: Long?)

/**
 * Where a drive is in its life. Only [Mounted] can be browsed; the others are
 * shown in the rail with a plain-words reason instead of being hidden, so a
 * stick this TV cannot read does not look like a stick the app failed to find.
 */
enum class VolumeState { Mounted, Checking, Ejecting, Unmounted, Unsupported, Waiting }

data class VolumeInfo(
    val id: String,
    val label: String,
    val path: String,
    val fsType: String,
    val removable: Boolean,
    val primary: Boolean,
    val total: Long,
    val free: Long,
    val readOnly: Boolean,
    val state: VolumeState = VolumeState.Mounted,
    /** One sentence for the rail and the banner when the drive is not browsable. */
    val note: String = "",
    /** True for sticks, card readers and disks that arrived over USB. */
    val usb: Boolean = false,
) {
    val usable: Boolean get() = state == VolumeState.Mounted && path.isNotEmpty()

    /** e.g. "NTFS · read-only", "ext4", "CHECKING DRIVE…". */
    val typeLabel: String
        get() = when (state) {
            VolumeState.Mounted -> {
                val base = fsType.uppercase().ifEmpty { if (primary) "INTERNAL" else "VOLUME" }
                if (readOnly) "$base · READ-ONLY" else base
            }
            VolumeState.Checking -> "CHECKING DRIVE…"
            VolumeState.Ejecting -> "EJECTING…"
            VolumeState.Unmounted -> "NOT MOUNTED"
            VolumeState.Unsupported -> "CAN'T READ FILESYSTEM"
            VolumeState.Waiting -> "WAITING FOR ANDROID…"
        }
}
