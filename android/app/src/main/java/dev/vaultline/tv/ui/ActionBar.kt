package dev.vaultline.tv.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** One button on the on-screen action bar. */
data class BarItem(
    val label: String,
    val value: String? = null,
)

/**
 * The always-on replacement for the remote's MENU key.
 *
 * Many TV remotes — including this panel's — never deliver KEYCODE_MENU, which
 * made an otherwise complete app unusable. These buttons are ordinary D-pad
 * targets: the bar is its own focus zone, LEFT/RIGHT move between buttons and
 * OK activates. A pointer tap also works, for air remotes that emit touches.
 *
 * The row is intentionally *not* focusable itself: focus is owned by the screen's
 * key handler so there is exactly one source of truth for where the D-pad is.
 */
@Composable
fun ActionBar(
    items: List<BarItem>,
    index: Int,
    focused: Boolean,
    modifier: Modifier = Modifier,
    onTap: (Int) -> Unit,
) {
    Row(
        modifier
            .fillMaxWidth()
            .height(52.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        BasicText(
            if (focused) "ACTIONS" else "▼ ACTIONS",
            style = VaultType.Micro.copy(
                color = if (focused) Vault.Accent else Vault.TextMuted,
            ),
            maxLines = 1,
        )
        Spacer(Modifier.width(6.dp))

        items.forEachIndexed { i, item ->
            val selected = focused && i == index
            Row(
                Modifier
                    .height(40.dp)
                    .clip(RoundedCornerShape(2.dp))
                    .background(if (selected) Vault.SurfaceRaised else Vault.Surface)
                    .border(
                        width = if (selected) 2.dp else 1.dp,
                        color = if (selected) Vault.Accent else Vault.Hairline,
                        shape = RoundedCornerShape(2.dp),
                    )
                    .pointerInput(i) { detectTapGestures { onTap(i) } }
                    .padding(horizontal = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                BasicText(
                    item.label,
                    style = VaultType.Micro.copy(
                        color = if (selected) Vault.TextPrimary else Vault.TextSecondary,
                        letterSpacing = 1.1f.sp,
                    ),
                    maxLines = 1,
                )
                item.value?.let { value ->
                    Spacer(Modifier.width(8.dp))
                    BasicText(
                        value,
                        style = VaultType.Micro.copy(
                            color = if (selected) Vault.Accent else Vault.TextMuted,
                            letterSpacing = 0.6.sp,
                        ),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }

        Spacer(Modifier.weight(1f))
        if (focused) {
            Box(
                Modifier
                    .height(40.dp)
                    .width(1.dp)
                    .background(Vault.Hairline),
            )
            Spacer(Modifier.width(10.dp))
            BasicText(
                "▲ BACK TO FILES",
                style = VaultType.Micro.copy(color = Vault.TextMuted),
                maxLines = 1,
            )
        }
    }
}
