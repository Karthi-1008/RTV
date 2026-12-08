package dev.vaultline.tv.core

import android.graphics.Bitmap
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.os.SystemClock
import android.util.Log

/**
 * One frame, decoded straight from the video track.
 *
 * `MediaMetadataRetriever` is the cheap way to get a preview, but on this TV it
 * returns nothing at all for AVI (MPEG-4 ASP), MPG (MPEG-2) and MXF, even
 * though the hardware decoder plays those files. This class does what the
 * player does: open the container with [MediaExtractor], configure the codec
 * from the track's own format, and keep the first frame that comes out.
 *
 * Only used as a fallback, so a file that the retriever can already read never
 * pays for this. One decode at a time and a hard time budget: a 1 GB TV cannot
 * afford a stuck codec, and a preview is not worth more than a second or two.
 */
internal object VideoFrame {
    private const val TIMEOUT_US = 10_000L
    private const val BUDGET_MS = 2_500L

    /** First decoded frame, or null when this file has no frame to give. */
    fun decode(path: String, maxDim: Int): Bitmap? {
        var extractor: MediaExtractor? = null
        var codec: MediaCodec? = null
        return try {
            extractor = MediaExtractor().apply { setDataSource(path) }
            val track = (0 until extractor.trackCount).firstOrNull { index ->
                extractor.getTrackFormat(index).getString(MediaFormat.KEY_MIME)
                    ?.startsWith("video/") == true
            } ?: return null

            val format = extractor.getTrackFormat(track)
            extractor.selectTrack(track)
            val mime = format.getString(MediaFormat.KEY_MIME) ?: return null
            // AVI/WMV on this TV expose no codec id at all; creating a decoder
            // for "video/x-unknown" only burns a second before failing.
            if (mime == "video/x-unknown") return null

            codec = MediaCodec.createDecoderByType(mime)
            codec.configure(format, null, null, 0)
            codec.start()

            val info = MediaCodec.BufferInfo()
            val deadline = SystemClock.elapsedRealtime() + BUDGET_MS
            var inputDone = false

            while (SystemClock.elapsedRealtime() < deadline) {
                if (!inputDone) {
                    val index = codec.dequeueInputBuffer(TIMEOUT_US)
                    if (index >= 0) {
                        val buffer = codec.getInputBuffer(index) ?: return null
                        val size = extractor.readSampleData(buffer, 0)
                        if (size < 0) {
                            codec.queueInputBuffer(
                                index, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM,
                            )
                            inputDone = true
                        } else {
                            codec.queueInputBuffer(index, 0, size, extractor.sampleTime, 0)
                            extractor.advance()
                        }
                    }
                }

                when (val output = codec.dequeueOutputBuffer(info, TIMEOUT_US)) {
                    MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> Unit
                    MediaCodec.INFO_TRY_AGAIN_LATER -> Unit
                    else -> if (output >= 0) {
                        val bitmap = runCatching { codec.getOutputImage(output) }
                            .getOrNull()
                            ?.let { image -> Yuv420.toBitmap(image, maxDim, subsample = true) }
                        codec.releaseOutputBuffer(output, false)
                        if (bitmap != null) return bitmap
                        return null
                    }
                }
            }
            null
        } catch (t: Throwable) {
            Log.i("Vaultline", "video frame failed path=$path why=${t.message}")
            null
        } finally {
            runCatching { codec?.stop() }
            runCatching { codec?.release() }
            runCatching { extractor?.release() }
        }
    }
}
