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
) {
    /** e.g. "NTFS · read-only", "ext4", "FUSE". */
    val typeLabel: String
        get() {
            val base = fsType.uppercase().ifEmpty { if (primary) "INTERNAL" else "VOLUME" }
            return if (readOnly) "$base · READ-ONLY" else base
        }
}
