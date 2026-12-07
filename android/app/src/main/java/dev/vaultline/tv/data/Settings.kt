package dev.vaultline.tv.data

import android.content.Context
import androidx.compose.runtime.mutableStateOf

/** Photo preview sizes offered in settings. Larger costs decode time on this SoC. */
val PHOTO_MAX_DIMS = listOf(960, 1280, 1600)

/** Thumbnail quality floor/ceiling offered in settings. */
val THUMB_QUALITIES = listOf(68, 76, 86)

/**
 * Every user-visible knob in one immutable record.
 *
 * The browser, the image viewer and the video player all read this instead of
 * their own copies, so changing a value in Settings takes effect the moment the
 * screen is closed. Persistence lives in [SettingsStore]; nothing here touches
 * disk so it stays trivially comparable and Compose-friendly.
 */
data class Settings(
    val layout: ViewMode = ViewMode.Grid,
    val sort: SortKey = SortKey.Name,
    val sortDesc: Boolean = false,
    val thumbnails: Boolean = true,
    val thumbnailQuality: Int = 76,
    val photoMaxDim: Int = 1280,
    /** Use the platform's NEON JPEG decoder for big photos (measured 3× faster). */
    val platformJpeg: Boolean = true,
    val resumeVideo: Boolean = true,
    /** Show the native/core timing readouts in the status strip. */
    val showTimings: Boolean = true,
)

/**
 * SharedPreferences-backed settings with a Compose-observable value.
 *
 * `current` is a snapshot state, so a `set {}` call recomposes whatever reads it
 * — no listeners, no flows, no manual invalidation.
 */
class SettingsStore(context: Context) {
    private val prefs = context.getSharedPreferences("vaultline-settings", Context.MODE_PRIVATE)

    val current = mutableStateOf(load())

    private fun load(): Settings {
        val defaults = Settings()
        fun viewMode(): ViewMode = prefs.getString(KEY_LAYOUT, null)
            ?.let { name -> runCatching { ViewMode.valueOf(name) }.getOrNull() }
            ?: defaults.layout
        fun sortKey(): SortKey = prefs.getString(KEY_SORT, null)
            ?.let { name -> runCatching { SortKey.valueOf(name) }.getOrNull() }
            ?: defaults.sort
        return Settings(
            layout = viewMode(),
            sort = sortKey(),
            sortDesc = prefs.getBoolean(KEY_SORT_DESC, defaults.sortDesc),
            thumbnails = prefs.getBoolean(KEY_THUMBS, defaults.thumbnails),
            thumbnailQuality = prefs.getInt(KEY_THUMB_QUALITY, defaults.thumbnailQuality),
            photoMaxDim = prefs.getInt(KEY_PHOTO_DIM, defaults.photoMaxDim),
            platformJpeg = prefs.getBoolean(KEY_PLATFORM_JPEG, defaults.platformJpeg),
            resumeVideo = prefs.getBoolean(KEY_RESUME, defaults.resumeVideo),
            showTimings = prefs.getBoolean(KEY_TIMINGS, defaults.showTimings),
        )
    }

    /** Applies a change and persists it. A no-op change writes nothing. */
    fun set(block: (Settings) -> Settings) {
        val next = block(current.value)
        if (next == current.value) return
        current.value = next
        prefs.edit()
            .putString(KEY_LAYOUT, next.layout.name)
            .putString(KEY_SORT, next.sort.name)
            .putBoolean(KEY_SORT_DESC, next.sortDesc)
            .putBoolean(KEY_THUMBS, next.thumbnails)
            .putInt(KEY_THUMB_QUALITY, next.thumbnailQuality)
            .putInt(KEY_PHOTO_DIM, next.photoMaxDim)
            .putBoolean(KEY_PLATFORM_JPEG, next.platformJpeg)
            .putBoolean(KEY_RESUME, next.resumeVideo)
            .putBoolean(KEY_TIMINGS, next.showTimings)
            .apply()
    }

    fun reset() {
        prefs.edit().clear().apply()
        current.value = Settings()
    }

    private companion object {
        const val KEY_LAYOUT = "layout"
        const val KEY_SORT = "sort"
        const val KEY_SORT_DESC = "sortDesc"
        const val KEY_THUMBS = "thumbnails"
        const val KEY_THUMB_QUALITY = "thumbQuality"
        const val KEY_PHOTO_DIM = "photoMaxDim"
        const val KEY_PLATFORM_JPEG = "platformJpeg"
        const val KEY_RESUME = "resumeVideo"
        const val KEY_TIMINGS = "showTimings"
    }
}
