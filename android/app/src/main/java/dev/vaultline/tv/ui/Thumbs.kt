package dev.vaultline.tv.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.sp
import dev.vaultline.tv.core.MediaFormats
import dev.vaultline.tv.core.ThumbnailStore

/** Longest edge of a cached preview. A 200 dp grid cell is ~200–300 px here. */
const val THUMB_WIDTH = 320

/**
 * One preview slot: the cached thumbnail when there is one, the class glyph
 * while it decodes and for everything that has no preview at all.
 *
 * The bitmap is fetched from the memory cache during composition (synchronous,
 * no flash) and only decoded in a coroutine when that misses.
 */
@Composable
fun FileThumb(
    path: String,
    cls: String,
    enabled: Boolean,
    quality: Int,
    modifier: Modifier = Modifier,
    focused: Boolean = false,
    contentScale: ContentScale = ContentScale.Crop,
) {
    val tint = if (focused) Vault.Accent else Vault.TextSecondary
    // The routing table decides, not the class alone: a format whose preview
    // would be slow or impossible keeps its glyph instead of spinning a worker.
    val eligible = enabled && MediaFormats.thumbnailRoute(path, cls) != null

    var bitmap by remember(path) { mutableStateOf(if (eligible) ThumbnailStore.cached(path) else null) }
    LaunchedEffect(path, eligible) {
        if (eligible && bitmap == null) {
            bitmap = ThumbnailStore.load(path, cls, THUMB_WIDTH, quality)
        }
    }

    Box(modifier, contentAlignment = Alignment.Center) {
        val image = bitmap
        when {
            image != null -> Image(
                bitmap = image.asImageBitmap(),
                contentDescription = null,
                contentScale = contentScale,
                modifier = Modifier.fillMaxSize(),
            )
            eligible -> {
                // Placeholder that still says "photo/video" while decoding.
                Glyph(cls, Modifier.fillMaxSize(0.34f), tint = Vault.TextMuted)
            }
            else -> Glyph(cls, Modifier.fillMaxSize(), tint = tint)
        }
    }
}

/** Small helper used by cells that show a duration/label over the preview. */
@Composable
fun ThumbBadge(text: String, modifier: Modifier = Modifier) {
    Box(
        modifier,
        contentAlignment = Alignment.Center,
    ) {
        BasicText(
            text,
            style = VaultType.Micro.copy(
                color = Vault.TextPrimary,
                letterSpacing = 0.8.sp,
                fontSize = 14.sp,
            ),
        )
    }
}
