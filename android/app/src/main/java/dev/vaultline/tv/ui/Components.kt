package dev.vaultline.tv.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.vaultline.tv.data.VolumeInfo

@Composable
fun Hairline(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().height(1.dp).background(Vault.Hairline))
}

@Composable
fun MicroLabel(text: String, color: Color = Vault.TextMuted, modifier: Modifier = Modifier) {
    BasicText(text, modifier, style = VaultType.Micro.copy(color = color))
}

/** Focus is structural: ring + raised surface + accent. Never colour alone. */
@Composable
fun FocusFrame(
    focused: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    Box(
        modifier
            .clip(RoundedCornerShape(3.dp))
            .background(if (focused) Vault.SurfaceRaised else Vault.Surface)
            .border(
                width = if (focused) 2.dp else 1.dp,
                color = if (focused) Vault.Accent else Vault.Hairline,
                shape = RoundedCornerShape(3.dp),
            ),
    ) { content() }
}

@Composable
fun CapacityBar(fraction: Float, modifier: Modifier = Modifier, color: Color = Vault.Accent) {
    val clamped = fraction.coerceIn(0f, 1f)
    Box(modifier.fillMaxWidth().height(3.dp).background(Vault.Hairline)) {
        if (clamped > 0f) {
            Box(Modifier.fillMaxWidth(clamped).fillMaxHeight().background(color))
        }
    }
}

@Composable
fun VolumeRow(volume: VolumeInfo, focused: Boolean, freeText: String, totalText: String) {
    FocusFrame(focused, Modifier.fillMaxWidth()) {
        Column(Modifier.padding(horizontal = 12.dp, vertical = 10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Glyph(
                    "drive",
                    Modifier.width(18.dp).height(18.dp),
                    tint = if (focused) Vault.Accent else Vault.TextSecondary,
                )
                Spacer(Modifier.width(8.dp))
                BasicText(
                    volume.label,
                    Modifier.weight(1f),
                    style = VaultType.Meta.copy(color = Vault.TextPrimary),
                    maxLines = 1,
                    overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                )
            }
            Spacer(Modifier.height(6.dp))
            CapacityBar(
                fraction = if (volume.total > 0) {
                    (volume.total - volume.free).toFloat() / volume.total.toFloat()
                } else 0f,
                color = if (volume.readOnly) Vault.AccentDim else Vault.Accent,
            )
            Spacer(Modifier.height(6.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                BasicText(
                    if (volume.usable) "$freeText free" else freeText,
                    Modifier.weight(1f),
                    style = VaultType.Micro.copy(color = Vault.TextMuted, letterSpacing = 0.4.sp),
                    maxLines = 1,
                    overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                )
                BasicText(
                    volume.typeLabel,
                    style = VaultType.Micro.copy(
                        color = if (volume.readOnly) Vault.AccentDim else Vault.TextMuted,
                        letterSpacing = 0.4.sp,
                    ),
                    maxLines = 1,
                )
            }
            BasicText(
                if (volume.usable) "of $totalText" else "",
                style = VaultType.Micro.copy(color = Vault.TextMuted.copy(alpha = 0.75f), letterSpacing = 0.4.sp),
                maxLines = 1,
            )
        }
    }
}

@Composable
fun FactColumn(label: String, value: String, modifier: Modifier = Modifier) {
    Column(modifier) {
        MicroLabel(label)
        Spacer(Modifier.height(4.dp))
        BasicText(
            value,
            style = VaultType.Body.copy(color = Vault.TextPrimary),
            maxLines = 1,
            overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
        )
    }
}

@Composable
fun RightAligned(text: String, modifier: Modifier = Modifier, style: androidx.compose.ui.text.TextStyle) {
    BasicText(text, modifier, style = style.copy(textAlign = TextAlign.End))
}
