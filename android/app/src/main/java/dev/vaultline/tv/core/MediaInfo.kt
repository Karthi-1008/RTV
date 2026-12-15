package dev.vaultline.tv.core

import android.media.MediaCodecList
import android.media.MediaExtractor
import android.media.MediaFormat
import dev.vaultline.core.NativeBridge
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * The full "everything about this file" report (the MediaInfo view).
 *
 * Two sources are merged:
 *  1. Rust (`NativeBridge.mediaInfo`): container, every track, colour depth, HDR
 *     signalling, tags, camera/EXIF, document properties. Header parsing only.
 *  2. The platform (`MediaExtractor` + `MediaCodecList`), added for audio and video:
 *     what Android itself sees and, most usefully on a TV, whether a decoder for each
 *     track exists here and whether it is hardware or software.
 *
 * A report never throws: a failure becomes a short "Error" section so the panel can
 * always show something.
 */
object MediaInfo {

    data class Section(val title: String, val fields: List<Pair<String, String>>)

    data class Report(val kind: String, val sections: List<Section>)

    suspend fun load(path: String): Report = withContext(Dispatchers.IO) {
        val sections = ArrayList<Section>()
        var kind = "unknown"
        var needsPlatform = false
        try {
            val json = NativeBridge.mediaInfo(path)
            val root = JSONObject(json ?: "{}")
            if (root.has("error")) {
                sections += Section("Error", listOf("Reason" to root.optString("message", "The file could not be read.")))
            } else {
                kind = root.optString("kind", "unknown")
                needsPlatform = root.optBoolean("needs_platform", false)
                val array = root.optJSONArray("sections")
                if (array != null) {
                    for (i in 0 until array.length()) {
                        val s = array.getJSONObject(i)
                        val fields = s.getJSONArray("fields")
                        val pairs = ArrayList<Pair<String, String>>(fields.length())
                        for (j in 0 until fields.length()) {
                            val pair = fields.getJSONArray(j)
                            pairs += pair.getString(0) to pair.getString(1)
                        }
                        sections += Section(s.getString("title"), pairs)
                    }
                }
            }
        } catch (t: Throwable) {
            sections += Section("Error", listOf("Reason" to "The report could not be read (${t.javaClass.simpleName})."))
        }

        if (needsPlatform) {
            val rustHasTracks = sections.any { it.title.startsWith("Video") || it.title.startsWith("Audio") }
            sections += runCatching { platformSections(path, compact = rustHasTracks) }.getOrDefault(emptyList())
        }
        Report(kind, sections)
    }

    // --- platform view ------------------------------------------------------------------

    private fun transferName(v: Int) = when (v) {
        MediaFormat.COLOR_TRANSFER_ST2084 -> "PQ (HDR10)"
        MediaFormat.COLOR_TRANSFER_HLG -> "HLG"
        MediaFormat.COLOR_TRANSFER_LINEAR -> "Linear"
        MediaFormat.COLOR_TRANSFER_SDR_VIDEO -> "SDR video"
        else -> "Code $v"
    }

    private fun standardName(v: Int) = when (v) {
        MediaFormat.COLOR_STANDARD_BT709 -> "BT.709"
        MediaFormat.COLOR_STANDARD_BT601_PAL -> "BT.601 PAL"
        MediaFormat.COLOR_STANDARD_BT601_NTSC -> "BT.601 NTSC"
        MediaFormat.COLOR_STANDARD_BT2020 -> "BT.2020"
        else -> "Code $v"
    }

    private fun intOrNull(f: MediaFormat, key: String): Int? =
        if (f.containsKey(key)) runCatching { f.getInteger(key) }.getOrNull() else null

    private fun decoderFor(format: MediaFormat): String {
        // The frame-rate key confuses findDecoderForFormat on some builds; the documented fix is to clear it.
        val copy = MediaFormat(format)
        copy.setString(MediaFormat.KEY_FRAME_RATE, null)
        val name = MediaCodecList(MediaCodecList.REGULAR_CODECS).findDecoderForFormat(copy)
            ?: return "None on this TV: this track will not play"
        val info = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.firstOrNull { it.name == name }
        val kind = when {
            info == null -> ""
            info.isHardwareAccelerated -> " (hardware)"
            info.isSoftwareOnly -> " (software)"
            else -> ""
        }
        return name + kind
    }

    private fun platformSections(path: String, compact: Boolean): List<Section> {
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(path)
            val out = ArrayList<Section>()
            val playback = ArrayList<Pair<String, String>>()
            var video = 0
            var audio = 0
            var other = 0
            for (i in 0 until extractor.trackCount) {
                val f = extractor.getTrackFormat(i)
                val mime = f.getString(MediaFormat.KEY_MIME) ?: continue
                val isVideo = mime.startsWith("video/")
                val isAudio = mime.startsWith("audio/")
                val label = when {
                    isVideo -> "Video #${++video}"
                    isAudio -> "Audio #${++audio}"
                    else -> "Other #${++other}"
                }
                if (isVideo || isAudio) {
                    playback += "$label ($mime)" to decoderFor(f)
                }
                if (compact) continue

                val fields = ArrayList<Pair<String, String>>()
                fields += "MIME type" to mime
                intOrNull(f, MediaFormat.KEY_WIDTH)?.let { fields += "Width" to "$it pixels" }
                intOrNull(f, MediaFormat.KEY_HEIGHT)?.let { fields += "Height" to "$it pixels" }
                intOrNull(f, MediaFormat.KEY_FRAME_RATE)?.let { fields += "Frame rate" to "$it FPS" }
                intOrNull(f, MediaFormat.KEY_BIT_RATE)?.let { fields += "Bit rate" to "${it / 1000} kb/s" }
                intOrNull(f, MediaFormat.KEY_PROFILE)?.let { fields += "Profile (platform code)" to "$it" }
                intOrNull(f, MediaFormat.KEY_LEVEL)?.let { fields += "Level (platform code)" to "$it" }
                intOrNull(f, MediaFormat.KEY_ROTATION)?.let { if (it != 0) fields += "Rotation" to "$it°" }
                intOrNull(f, MediaFormat.KEY_COLOR_STANDARD)?.let { fields += "Color standard" to standardName(it) }
                intOrNull(f, MediaFormat.KEY_COLOR_TRANSFER)?.let { fields += "Transfer function" to transferName(it) }
                intOrNull(f, MediaFormat.KEY_COLOR_RANGE)?.let {
                    fields += "Color range" to if (it == MediaFormat.COLOR_RANGE_FULL) "Full" else "Limited"
                }
                if (f.containsKey(MediaFormat.KEY_HDR_STATIC_INFO)) fields += "HDR static metadata" to "Present"
                intOrNull(f, MediaFormat.KEY_CHANNEL_COUNT)?.let { fields += "Channel(s)" to "$it" }
                intOrNull(f, MediaFormat.KEY_SAMPLE_RATE)?.let { fields += "Sampling rate" to "${it / 1000.0} kHz" }
                intOrNull(f, MediaFormat.KEY_PCM_ENCODING)?.let {
                    fields += "PCM encoding" to when (it) {
                        2 -> "16-bit"
                        3 -> "8-bit"
                        4 -> "32-bit float"
                        else -> "Code $it"
                    }
                }
                if (f.containsKey(MediaFormat.KEY_LANGUAGE)) {
                    f.getString(MediaFormat.KEY_LANGUAGE)?.takeIf { it != "und" }?.let { fields += "Language" to it }
                }
                if (f.containsKey(MediaFormat.KEY_DURATION)) {
                    fields += "Duration" to "${f.getLong(MediaFormat.KEY_DURATION) / 1_000_000} s"
                }
                if (isVideo || isAudio) fields += "Decoder on this TV" to decoderFor(f)
                out += Section("Platform: $label", fields)
            }
            if (playback.isNotEmpty()) out += Section("Playback on this TV", playback)
            return out
        } finally {
            runCatching { extractor.release() }
        }
    }
}
