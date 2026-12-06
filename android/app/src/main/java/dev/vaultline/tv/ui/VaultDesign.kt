package dev.vaultline.tv.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.vaultline.tv.R

/**
 * Vaultline design tokens.
 *
 * Deliberate choices, not defaults:
 *  - Near-black neutral surfaces with a warm cast, not blue-grey Material.
 *  - One accent (copper) used only for focus and live state.
 *  - Semantic colours exist only for destructive/ok state.
 *  - Condensed grotesque for scanning at 3 m; mono for machine facts.
 */
object Vault {
    val Bg = Color(0xFF0C0D0F)
    val Surface = Color(0xFF141619)
    val SurfaceRaised = Color(0xFF1B1E23)
    val SurfaceSunken = Color(0xFF08090A)
    val Hairline = Color(0xFF272B31)
    val TextPrimary = Color(0xFFEDEAE4)
    val TextSecondary = Color(0xFF9DA3AA)
    val TextMuted = Color(0xFF6B7177)
    val Accent = Color(0xFFE0A458)
    val AccentDim = Color(0xFF7A5A32)
    val Danger = Color(0xFFD9605A)
    val Ok = Color(0xFF7FB069)

    /** 5% overscan-safe gutter on a 960 dp wide TV viewport. */
    val Gutter = 48.dp
}

object VaultType {
    private val Condensed = FontFamily(
        Font(R.font.plex_cond_regular, FontWeight.Normal),
        Font(R.font.plex_cond_semibold, FontWeight.SemiBold),
    )
    private val MonoFamily = FontFamily(Font(R.font.plex_mono_regular, FontWeight.Normal))

    val Display = TextStyle(
        fontFamily = Condensed,
        fontWeight = FontWeight.SemiBold,
        fontSize = 34.sp,
        lineHeight = 38.sp,
        letterSpacing = 0.2.sp,
    )
    val Title = TextStyle(
        fontFamily = Condensed,
        fontWeight = FontWeight.SemiBold,
        fontSize = 28.sp,
        lineHeight = 32.sp,
    )
    val Body = TextStyle(
        fontFamily = Condensed,
        fontWeight = FontWeight.Normal,
        fontSize = 24.sp,
        lineHeight = 28.sp,
    )
    val BodyStrong = TextStyle(
        fontFamily = Condensed,
        fontWeight = FontWeight.SemiBold,
        fontSize = 24.sp,
        lineHeight = 28.sp,
    )
    val Meta = TextStyle(
        fontFamily = Condensed,
        fontWeight = FontWeight.Normal,
        fontSize = 20.sp,
        lineHeight = 24.sp,
    )
    /** Uppercase micro label. Always paired with letter spacing. */
    val Micro = TextStyle(
        fontFamily = Condensed,
        fontWeight = FontWeight.SemiBold,
        fontSize = 16.sp,
        lineHeight = 20.sp,
        letterSpacing = 1.6.sp,
    )
    val Mono = TextStyle(
        fontFamily = MonoFamily,
        fontWeight = FontWeight.Normal,
        fontSize = 18.sp,
        lineHeight = 22.sp,
    )
}
