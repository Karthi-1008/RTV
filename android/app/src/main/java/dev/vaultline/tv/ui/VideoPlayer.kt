package dev.vaultline.tv.ui

import android.content.Context
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import dev.vaultline.tv.core.ThumbnailStore
import dev.vaultline.tv.data.FileRow
import kotlinx.coroutines.delay
import java.io.File
import java.util.Locale

/**
 * Playback is Media3 + the TV's hardware decoder on purpose: hardware HEVC/AV1
 * at 1080p is the only path that stays smooth on an MT5867. Rust's job here is
 * probing (later phase) and the data source, not the decode loop.
 */
@Composable
fun VideoPlayer(
    file: FileRow,
    onClose: () -> Unit,
    token: String = "",
    resumeVideos: Boolean = true,
) {
    val context = LocalContext.current
    var chromeVisible by remember { mutableStateOf(true) }
    var barIndex by remember { mutableIntStateOf(0) }
    var barFocused by remember { mutableStateOf(false) }
    var showInfo by remember { mutableStateOf(false) }
    var errorText by remember { mutableStateOf<String?>(null) }
    var errorDetail by remember { mutableStateOf<String?>(null) }
    var position by remember { mutableLongStateOf(0L) }
    var duration by remember { mutableLongStateOf(0L) }
    var isPlaying by remember { mutableStateOf(false) }
    var ended by remember { mutableStateOf(false) }
    val focusRequester = remember { FocusRequester() }
    val barItems = listOf(
        BarItem(if (isPlaying) "PAUSE" else "PLAY"),
        BarItem("−10s"),
        BarItem("+10s"),
        BarItem("INFO"),
        BarItem("CLOSE"),
    )
    val prefs = remember { context.getSharedPreferences("vaultline-playback", Context.MODE_PRIVATE) }
    // Decoder fallback lets Media3 move from a hardware decoder to another
    // (including a software one) when the first one rejects the stream. Without
    // it, a format the first decoder dislikes fails even if the device can play
    // it through a second decoder.
    val player = remember {
        val renderers = DefaultRenderersFactory(context).setEnableDecoderFallback(true)
        ExoPlayer.Builder(context, renderers).build()
    }

    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) {
                errorText = explainPlayback(error, file.name)
                errorDetail = error.message
                // One machine-readable line per failure: the media-matrix runs
                // classify results from logcat instead of screenshots.
                android.util.Log.w(
                    "Vaultline",
                    "play error token=$token ${file.name} code=${error.errorCode} name=${error.errorCodeName} why=${error.message}",
                )
            }

            override fun onIsPlayingChanged(playing: Boolean) {
                isPlaying = playing
            }

            override fun onPlaybackStateChanged(state: Int) {
                ended = state == Player.STATE_ENDED
                if (state == Player.STATE_READY) {
                    duration = player.duration.coerceAtLeast(0L)
                    val video = player.currentTracks.groups
                        .firstOrNull { it.type == C.TRACK_TYPE_VIDEO }
                        ?.let { group -> (0 until group.length).map { group.getTrackFormat(it) }.firstOrNull() }
                    val audio = player.currentTracks.groups
                        .firstOrNull { it.type == C.TRACK_TYPE_AUDIO }
                        ?.let { group -> (0 until group.length).map { group.getTrackFormat(it) }.firstOrNull() }
                    android.util.Log.i(
                        "Vaultline",
                        "play ready token=$token ${file.name} video=${video?.codecs} ${video?.width}x${video?.height} " +
                            "fps=${video?.frameRate} bitrate=${video?.bitrate} transfer=${video?.colorInfo?.colorTransfer} " +
                            "audio=${audio?.codecs} audioBitrate=${audio?.bitrate}",
                    )
                }
            }
        }
        player.addListener(listener)

        val resumeAt = if (resumeVideos) prefs.getLong(file.path, 0L) else 0L
        player.setMediaItem(buildMediaItem(file))
        player.prepare()
        if (resumeAt > 5_000L) player.seekTo(resumeAt)
        player.playWhenReady = true

        onDispose {
            val last = player.currentPosition
            if (resumeVideos && last > 5_000L && player.duration > 60_000L) {
                prefs.edit().putLong(file.path, last).apply()
            }
            player.removeListener(listener)
            player.release()
        }
    }

    LaunchedEffect(Unit) { runCatching { focusRequester.requestFocus() } }

    // Keep the grid behind the player from decoding previews while video is
    // playing: this SoC has one core cluster and the player needs it.
    DisposableEffect(Unit) {
        ThumbnailStore.enterInteractive()
        onDispose { ThumbnailStore.exitInteractive() }
    }

    LaunchedEffect(isPlaying, chromeVisible, barFocused) {
        if (chromeVisible && isPlaying && !barFocused) {
            delay(3_500)
            chromeVisible = false
        }
    }

    LaunchedEffect(Unit) {
        while (true) {
            position = player.currentPosition
            if (player.duration > 0) duration = player.duration
            delay(400)
        }
    }

    fun togglePlay() {
        when {
            ended -> {
                player.seekTo(0)
                ended = false
                player.play()
            }
            player.isPlaying -> player.pause()
            else -> player.play()
        }
        chromeVisible = true
    }

    fun runBarAction(i: Int) {
        when (i) {
            0 -> togglePlay()
            1 -> player.seekTo((player.currentPosition - 10_000L).coerceAtLeast(0L))
            2 -> player.seekTo(player.currentPosition + 10_000L)
            3 -> showInfo = !showInfo
            4 -> onClose()
        }
        chromeVisible = true
    }

    BackHandler {
        if (barFocused) {
            barFocused = false
            return@BackHandler
        }
        val last = player.currentPosition
        if (last > 5_000L) prefs.edit().putLong(file.path, last).apply()
        onClose()
    }

    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black)
            .focusRequester(focusRequester)
            .focusable()
            .onKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onKeyEvent false
                val repeat = event.nativeKeyEvent.repeatCount > 0

                if (barFocused) {
                    return@onKeyEvent when (event.key) {
                        Key.DirectionLeft -> {
                            barIndex = (barIndex - 1).coerceAtLeast(0)
                            true
                        }
                        Key.DirectionRight -> {
                            barIndex = (barIndex + 1).coerceAtMost(barItems.lastIndex)
                            true
                        }
                        Key.DirectionUp -> {
                            barFocused = false
                            true
                        }
                        Key.DirectionCenter, Key.Enter -> {
                            if (!repeat) runBarAction(barIndex)
                            true
                        }
                        else -> false
                    }
                }

                when (event.key) {
                    Key.DirectionCenter, Key.Enter, Key.MediaPlayPause -> {
                        togglePlay()
                        true
                    }
                    Key.DirectionLeft -> {
                        player.seekTo((player.currentPosition - 10_000L).coerceAtLeast(0L))
                        chromeVisible = true
                        true
                    }
                    Key.DirectionRight -> {
                        player.seekTo(player.currentPosition + 10_000L)
                        chromeVisible = true
                        true
                    }
                    Key.DirectionUp -> {
                        chromeVisible = true
                        true
                    }
                    // Hidden chrome → show it; visible chrome → move focus into
                    // the on-screen buttons. This is the whole reason the player
                    // no longer needs the remote's MENU key.
                    Key.DirectionDown -> {
                        if (!chromeVisible) {
                            chromeVisible = true
                        } else {
                            barFocused = true
                            barIndex = 0
                        }
                        true
                    }
                    Key.Menu -> {
                        chromeVisible = true
                        barFocused = true
                        barIndex = 0
                        true
                    }
                    else -> false
                }
            },
    ) {
        val exo = player
        AndroidView(
            factory = { ctx ->
                PlayerView(ctx).apply {
                    useController = false
                    setPlayer(exo)
                }
            },
            modifier = Modifier.fillMaxSize(),
            update = { view -> view.setPlayer(exo) },
        )

        if (chromeVisible && errorText == null) {
            Column(
                Modifier
                    .align(Alignment.BottomCenter)
                    .fillMaxWidth()
                    .background(Color(0xD9000000))
                    .padding(horizontal = 48.dp, vertical = 20.dp),
            ) {
                BasicText(
                    file.name,
                    style = VaultType.Body.copy(color = Vault.TextPrimary),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.height(10.dp))
                val fraction = if (duration > 0) {
                    (position.toFloat() / duration.toFloat()).coerceIn(0f, 1f)
                } else {
                    0f
                }
                Box(Modifier.fillMaxWidth().height(3.dp).background(Vault.Hairline)) {
                    Box(Modifier.fillMaxWidth(fraction).height(3.dp).background(Vault.Accent))
                }
                Spacer(Modifier.height(8.dp))
                ActionBar(
                    items = barItems,
                    index = barIndex,
                    focused = barFocused,
                    onTap = { tapped ->
                        barIndex = tapped
                        barFocused = true
                        runBarAction(tapped)
                    },
                )
                Spacer(Modifier.height(4.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    BasicText(
                        timeText(position),
                        style = VaultType.Mono.copy(color = Vault.TextSecondary),
                    )
                    Spacer(Modifier.weight(1f))
                    if (showInfo) {
                        val format = player.videoFormat
                        val facts = if (format != null && format.width > 0) {
                            "${format.width}×${format.height}"
                        } else {
                            file.classLabel
                        }
                        BasicText(
                            facts,
                            style = VaultType.Mono.copy(color = Vault.TextMuted),
                        )
                        Spacer(Modifier.weight(1f))
                    }
                    BasicText(
                        timeText(duration),
                        style = VaultType.Mono.copy(color = Vault.TextMuted),
                    )
                }
            }
        }

        if (showInfo) {
            Column(
                Modifier
                    .align(Alignment.TopStart)
                    .padding(start = 48.dp, top = 36.dp)
                    .background(Vault.Surface)
                    .padding(16.dp),
            ) {
                MicroLabel("PLAYBACK", color = Vault.Accent)
                Spacer(Modifier.height(8.dp))
                val format = player.videoFormat
                BasicText(
                    buildString {
                        append(file.classLabel.uppercase())
                        append("  ·  ")
                        append(file.path.substringAfterLast('.', "").uppercase())
                        if (format != null) {
                            append("\n${format.width} × ${format.height}")
                            if (format.frameRate > 0) append("  ${format.frameRate.toInt()} fps")
                            if (!format.codecs.isNullOrEmpty()) append("  ${format.codecs}")
                        }
                    },
                    style = VaultType.Meta.copy(color = Vault.TextSecondary),
                )
                Spacer(Modifier.height(8.dp))
                BasicText(
                    "OK play/pause · ← → seek 10s · BACK close",
                    style = VaultType.Micro.copy(color = Vault.TextMuted, letterSpacing = 1.sp),
                )
            }
        }

        errorText?.let { message ->
            Column(
                Modifier
                    .align(Alignment.Center)
                    .width(720.dp)
                    .background(Color(0xE6000000))
                    .padding(24.dp),
            ) {
                BasicText(
                    "Can't play this file",
                    style = VaultType.Title.copy(color = Vault.TextPrimary),
                )
                Spacer(Modifier.height(10.dp))
                BasicText(
                    message,
                    style = VaultType.Meta.copy(color = Vault.TextSecondary),
                )
                Spacer(Modifier.height(12.dp))
                errorDetail?.let { detail ->
                    Spacer(Modifier.height(10.dp))
                    BasicText(
                        detail,
                        style = VaultType.Micro.copy(color = Vault.TextMuted, letterSpacing = 0.2.sp),
                        maxLines = 4,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Spacer(Modifier.height(12.dp))
                BasicText(
                    "BACK returns to the folder.",
                    style = VaultType.Meta.copy(color = Vault.TextMuted),
                )
            }
        }
    }
}

private fun buildMediaItem(file: FileRow): MediaItem {
    val target = File(file.path)
    val base = target.name.substringBeforeLast('.')
    val subtitles = listOf(
        "srt" to "application/x-subrip",
        "ass" to "text/x-ssa",
        "ssa" to "text/x-ssa",
        "vtt" to "text/vtt",
    ).mapNotNull { (extension, mime) ->
        val sidecar = File(target.parentFile, "$base.$extension")
        if (!sidecar.exists()) {
            null
        } else {
            MediaItem.SubtitleConfiguration.Builder(Uri.fromFile(sidecar))
                .setMimeType(mime)
                .setSelectionFlags(C.SELECTION_FLAG_DEFAULT)
                .build()
        }
    }

    val builder = MediaItem.Builder().setUri(Uri.fromFile(target))
    if (subtitles.isNotEmpty()) builder.setSubtitleConfigurations(subtitles)
    return builder.build()
}

/**
 * Media3's message is accurate but unreadable on a TV. This keeps the precise
 * cause (it stays in the detail line) and says what the user can do about it.
 */
private fun explainPlayback(error: PlaybackException, fileName: String): String {
    val raw = error.message.orEmpty()
    val extension = fileName.substringAfterLast('.', "").lowercase()
    val codec = Regex("video/([A-Za-z0-9._-]+)").find(raw)?.groupValues?.getOrNull(1)
    val tenBit = raw.contains("10bit", ignoreCase = true)
    // avc1.PPCCLL: PP is profile_idc. 110 (0x6E) is High 10, 122 High 4:2:2,
    // 244 High 4:4:4 — none of them exist in this TV's hardware decoder.
    val avcProfile = Regex("avc1\\.([0-9A-Fa-f]{2})")
        .find(raw)?.groupValues?.getOrNull(1)?.toIntOrNull(16)
    val hevcMain10 = Regex("hvc1\\.2\\.").containsMatchIn(raw)

    return when {
        // Measured on this TV: AVI (MPEG-4 ASP), MPEG-TS, MKV, MP4 and WebM all
        // open. WMV/ASF and RealMedia have no extractor at all, so for those the
        // container is the problem and remuxing is the fix.
        extension in setOf("wmv", "asf", "rmvb", "rm") ->
            "The Android player has no ${extension.uppercase()} reader. Remux to MP4 or MKV without re-encoding."
        raw.contains("UnrecognizedInputFormat", ignoreCase = true) ->
            "This container is not recognised by the Android player. MP4, MKV, WebM and TS are supported."
        avcProfile == 110 ->
            "This is 10-bit H.264 (High 10). The TV's H.264 decoder is 8-bit only, so this file cannot play as-is. Re-encode to 8-bit H.264 or HEVC."
        avcProfile != null && avcProfile >= 122 ->
            "This is ${if (avcProfile == 122) "High 4:2:2 10-bit" else "High 4:4:4"} H.264 (profile ${avcProfile}), " +
                "which this TV's hardware decoder cannot open. " +
                "Convert it on a computer: tools/convert-for-tv.sh \"$fileName\" (gives an 8-bit 1080p .tv.mp4 that plays)."
        hevcMain10 ->
            "This is 10-bit HEVC, which this TV's decoder rejected. An 8-bit release will play."
        tenBit && codec?.startsWith("avc") == true ->
            "This is 10-bit H.264. The TV's H.264 decoder accepts 8-bit only, so this file cannot play here. Re-encode to 8-bit H.264 or HEVC."
        tenBit && codec?.startsWith("hevc") == true ->
            "This is 10-bit HEVC and the TV rejected it. An 8-bit release will play."
        raw.contains("NO_EXCEEDS_CAPABILITIES", ignoreCase = true) ->
            "This file's ${codec ?: "video"} profile is outside what this TV can decode."
        raw.contains("dts", ignoreCase = true) ->
            "This TV has no DTS audio decoder. Use a release with AC-3 or AAC audio."
        error.errorCode == PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED ->
            "This TV has no decoder for ${codec ?: "this codec"}."
        else -> "The decoder failed (${error.errorCodeName})."
    }
}

private fun timeText(millis: Long): String {
    if (millis <= 0) return "--:--"
    val totalSeconds = millis / 1000
    val hours = totalSeconds / 3600
    val minutes = (totalSeconds % 3600) / 60
    val seconds = totalSeconds % 60
    return if (hours > 0) {
        String.format(Locale.US, "%d:%02d:%02d", hours, minutes, seconds)
    } else {
        String.format(Locale.US, "%d:%02d", minutes, seconds)
    }
}
