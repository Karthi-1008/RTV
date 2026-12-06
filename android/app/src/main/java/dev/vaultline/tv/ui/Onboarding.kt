package dev.vaultline.tv.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.vaultline.tv.data.StorageRepository

/**
 * Shown only when all-files access is missing. On many cheap TVs the Settings app
 * has no MANAGE_EXTERNAL_STORAGE screen at all, so the adb fallback is part of
 * the screen rather than a support note buried in a README.
 */
@Composable
fun OnboardingScreen(repo: StorageRepository, onRecheck: () -> Unit, onExit: () -> Unit) {
    var actionIndex by remember { mutableIntStateOf(0) }
    var message by remember { mutableStateOf<String?>(null) }
    val focusRequester = remember { FocusRequester() }

    LaunchedEffect(Unit) { runCatching { focusRequester.requestFocus() } }

    Box(
        Modifier
            .fillMaxSize()
            .background(Vault.Bg)
            .padding(horizontal = Vault.Gutter, vertical = 44.dp)
            .focusRequester(focusRequester)
            .focusable()
            .onKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onKeyEvent false
                when (event.key) {
                    Key.DirectionUp, Key.DirectionDown -> {
                        actionIndex = 1 - actionIndex
                        true
                    }
                    Key.DirectionLeft, Key.DirectionRight -> {
                        actionIndex = 1 - actionIndex
                        true
                    }
                    Key.DirectionCenter, Key.Enter -> {
                        if (event.nativeKeyEvent.repeatCount == 0) {
                            if (actionIndex == 0) {
                                val opened = repo.openAllFilesSettings()
                                if (!opened) {
                                    message = "This TV's settings app has no all-files screen. " +
                                        "Run the adb command below, then choose Recheck."
                                }
                            } else {
                                onRecheck()
                            }
                        }
                        true
                    }
                    Key.Back, Key.Escape -> {
                        onExit()
                        true
                    }
                    else -> false
                }
            },
    ) {
        Column(Modifier.fillMaxSize()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.width(4.dp).height(30.dp).background(Vault.Accent))
                Spacer(Modifier.width(14.dp))
                BasicText("VAULTLINE", style = VaultType.Display.copy(color = Vault.TextPrimary, letterSpacing = 2.sp))
            }

            Spacer(Modifier.height(40.dp))
            MicroLabel("SETUP  ·  ONE STEP")
            Spacer(Modifier.height(14.dp))
            BasicText(
                "Vaultline needs to see your drives",
                style = VaultType.Display.copy(color = Vault.TextPrimary),
            )
            Spacer(Modifier.height(18.dp))
            BasicText(
                "Android hides removable storage from file managers unless you grant all-files access. " +
                    "Without it, Vaultline can only show the app's own folders.",
                Modifier.fillMaxWidth(0.66f),
                style = VaultType.Body.copy(color = Vault.TextSecondary),
            )

            Spacer(Modifier.height(32.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                OnboardingAction("Open system settings", actionIndex == 0)
                OnboardingAction("Recheck access", actionIndex == 1)
            }

            message?.let {
                Spacer(Modifier.height(20.dp))
                BasicText(it, style = VaultType.Body.copy(color = Vault.Danger), modifier = Modifier.fillMaxWidth(0.7f))
            }

            Spacer(Modifier.weight(1f))
            Column(
                Modifier
                    .fillMaxWidth()
                    .background(Vault.Surface)
                    .border(1.dp, Vault.Hairline)
                    .padding(16.dp),
            ) {
                MicroLabel("IF THAT SCREEN IS MISSING")
                Spacer(Modifier.height(8.dp))
                BasicText(
                    "adb shell appops set --uid dev.vaultline.tv MANAGE_EXTERNAL_STORAGE allow",
                    style = VaultType.Mono.copy(color = Vault.TextPrimary),
                )
            }
            Spacer(Modifier.height(12.dp))
            MicroLabel("OK SELECT   BACK EXIT", color = Vault.TextMuted)
        }
    }
}

@Composable
private fun OnboardingAction(label: String, selected: Boolean) {
    Box(
        Modifier
            .height(56.dp)
            .clip(RoundedCornerShape(2.dp))
            .background(if (selected) Vault.SurfaceRaised else Vault.Surface)
            .border(
                if (selected) 2.dp else 1.dp,
                if (selected) Vault.Accent else Vault.Hairline,
                RoundedCornerShape(2.dp),
            )
            .padding(horizontal = 22.dp),
        contentAlignment = Alignment.Center,
    ) {
        BasicText(
            label,
            style = VaultType.BodyStrong.copy(
                color = if (selected) Vault.TextPrimary else Vault.TextSecondary,
            ),
        )
    }
}
