package dev.vaultline.tv.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.vaultline.core.NativeBridge
import dev.vaultline.tv.core.FileOps

/**
 * Overlays for cut / copy / paste / delete. Same rules as the rest of the
 * shell: D-pad only, focus shown by ring + surface (never colour alone), and
 * the destructive choice is never the one focused first.
 */

/** Accent tick shown on a marked file or row. */
@Composable
fun MarkBadge(size: Dp = 22.dp) {
    Canvas(Modifier.size(size).clip(RoundedCornerShape(2.dp))) {
        drawRect(Vault.Accent)
        val w = this.size.width
        val h = this.size.height
        val tick = Path().apply {
            moveTo(w * 0.22f, h * 0.52f)
            lineTo(w * 0.42f, h * 0.72f)
            lineTo(w * 0.78f, h * 0.30f)
        }
        drawPath(tick, Vault.Bg, style = Stroke(width = w * 0.14f))
    }
}

/** One-line message above the action bar (results, hints, drive events). */
@Composable
fun InfoBanner(text: String) {
    Row(
        Modifier
            .fillMaxWidth()
            .height(40.dp)
            .background(Vault.Surface),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(4.dp).height(40.dp).background(Vault.Accent))
        Spacer(Modifier.width(14.dp))
        BasicText(
            text,
            Modifier.weight(1f).padding(end = 16.dp),
            style = VaultType.Meta.copy(color = Vault.TextPrimary),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun DeleteOverlay(count: Int, firstName: String, choice: Int) {
    Box(Modifier.fillMaxSize().background(Color(0xCC000000))) {
        Column(
            Modifier
                .align(Alignment.Center)
                .width(560.dp)
                .background(Vault.Surface)
                .border(1.dp, Vault.Hairline)
                .padding(26.dp),
        ) {
            BasicText(
                if (count == 1) "Delete this item?" else "Delete $count items?",
                style = VaultType.Title.copy(color = Vault.TextPrimary),
            )
            Spacer(Modifier.height(8.dp))
            BasicText(
                if (count == 1) firstName else "$firstName and ${count - 1} more",
                style = VaultType.Body.copy(color = Vault.TextSecondary),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.height(8.dp))
            BasicText(
                "There is no recycle bin. This cannot be undone.",
                style = VaultType.Meta.copy(color = Vault.Danger),
            )
            Spacer(Modifier.height(20.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                OverlayChoice("Cancel", selected = choice == 0, danger = false)
                OverlayChoice("Delete", selected = choice == 1, danger = true)
            }
        }
    }
}

@Composable
private fun OverlayChoice(label: String, selected: Boolean, danger: Boolean) {
    val ring = if (danger) Vault.Danger else Vault.Accent
    Box(
        Modifier
            .width(200.dp)
            .height(56.dp)
            .clip(RoundedCornerShape(2.dp))
            .background(if (selected) Vault.SurfaceRaised else Color.Transparent)
            .border(
                if (selected) 2.dp else 1.dp,
                if (selected) ring else Vault.Hairline,
                RoundedCornerShape(2.dp),
            ),
        contentAlignment = Alignment.Center,
    ) {
        BasicText(
            label,
            style = VaultType.Body.copy(
                color = if (selected) Vault.TextPrimary else Vault.TextSecondary,
            ),
        )
    }
}

@Composable
fun OperationOverlay(progress: FileOps.Progress) {
    Box(Modifier.fillMaxSize().background(Color(0xCC000000))) {
        Column(
            Modifier
                .align(Alignment.Center)
                .width(620.dp)
                .background(Vault.Surface)
                .border(1.dp, Vault.Hairline)
                .padding(26.dp),
        ) {
            MicroLabel(progress.title.uppercase(), color = Vault.Accent)
            Spacer(Modifier.height(10.dp))
            BasicText(
                progress.name.ifEmpty { "Finishing…" },
                style = VaultType.Title.copy(color = Vault.TextPrimary),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.height(18.dp))
            CapacityBar(progress.fraction)
            Spacer(Modifier.height(12.dp))
            Row(Modifier.fillMaxWidth()) {
                val items = if (progress.totalItems > 0) {
                    "${minOf(progress.doneItems + 1, progress.totalItems)} of ${progress.totalItems}"
                } else ""
                val bytes = if (progress.totalBytes > 0) {
                    "  ·  ${size(progress.doneBytes)} of ${size(progress.totalBytes)}"
                } else ""
                BasicText(
                    items + bytes,
                    Modifier.weight(1f),
                    style = VaultType.Meta.copy(color = Vault.TextSecondary),
                    maxLines = 1,
                )
                val speed = progress.bytesPerSecond
                if (speed > 0) {
                    BasicText(
                        "${size(speed)}/s",
                        style = VaultType.Mono.copy(color = Vault.TextMuted),
                        maxLines = 1,
                    )
                }
            }
            Spacer(Modifier.height(18.dp))
            MicroLabel("BACK  CANCEL")
        }
    }
}

private fun size(bytes: Long): String =
    runCatching { NativeBridge.formatBytes(bytes) }.getOrDefault("$bytes B")
