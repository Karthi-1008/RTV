package dev.vaultline.tv.ui

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import kotlin.math.min

/**
 * Hand-drawn 24-unit icon set. Built from paths at draw time so every glyph
 * shares one stroke weight and optical size; no emoji, no font icons, no
 * mismatched third-party icon packs.
 */
@Composable
fun Glyph(
    cls: String,
    modifier: Modifier = Modifier,
    tint: Color = Vault.TextSecondary,
) {
    Canvas(modifier) {
        val s = min(size.width, size.height)
        val stroke = maxOf(1.5f, s * 0.085f)
        val style = Stroke(width = stroke, cap = StrokeCap.Round, join = StrokeJoin.Round)
        val path = Path()

        fun line(x1: Float, y1: Float, x2: Float, y2: Float) {
            path.moveTo(x1 * s, y1 * s)
            path.lineTo(x2 * s, y2 * s)
        }

        fun rect(l: Float, t: Float, r: Float, b: Float) {
            path.moveTo(l * s, t * s)
            path.lineTo(r * s, t * s)
            path.lineTo(r * s, b * s)
            path.lineTo(l * s, b * s)
            path.close()
        }

        when (cls) {
            "folder" -> {
                path.moveTo(0.07f * s, 0.30f * s)
                path.lineTo(0.40f * s, 0.30f * s)
                path.lineTo(0.48f * s, 0.40f * s)
                path.lineTo(0.93f * s, 0.40f * s)
                path.lineTo(0.93f * s, 0.85f * s)
                path.lineTo(0.07f * s, 0.85f * s)
                path.close()
            }
            "drive" -> {
                path.moveTo(0.14f * s, 0.30f * s)
                path.lineTo(0.86f * s, 0.30f * s)
                path.lineTo(0.86f * s, 0.70f * s)
                path.lineTo(0.14f * s, 0.70f * s)
                path.close()
                line(0.14f, 0.86f, 0.86f, 0.86f)
                path.moveTo(0.68f * s, 0.50f * s)
                path.lineTo(0.76f * s, 0.50f * s)
            }
            "image" -> {
                rect(0.10f, 0.18f, 0.90f, 0.82f)
                drawCircle(
                    color = tint,
                    radius = 0.075f * s,
                    center = Offset(0.34f * s, 0.39f * s),
                    style = style,
                )
                path.moveTo(0.16f * s, 0.76f * s)
                path.lineTo(0.42f * s, 0.52f * s)
                path.lineTo(0.58f * s, 0.68f * s)
                path.lineTo(0.70f * s, 0.56f * s)
                path.lineTo(0.84f * s, 0.76f * s)
            }
            "video" -> {
                rect(0.08f, 0.22f, 0.92f, 0.78f)
                path.moveTo(0.42f * s, 0.38f * s)
                path.lineTo(0.66f * s, 0.50f * s)
                path.lineTo(0.42f * s, 0.62f * s)
                path.close()
            }
            "audio" -> {
                line(0.46f, 0.72f, 0.46f, 0.26f)
                line(0.46f, 0.26f, 0.78f, 0.20f)
                line(0.78f, 0.20f, 0.78f, 0.64f)
                drawCircle(
                    color = tint,
                    radius = 0.10f * s,
                    center = Offset(0.36f * s, 0.72f * s),
                    style = style,
                )
                drawCircle(
                    color = tint,
                    radius = 0.10f * s,
                    center = Offset(0.68f * s, 0.64f * s),
                    style = style,
                )
            }
            "document" -> {
                path.moveTo(0.20f * s, 0.10f * s)
                path.lineTo(0.62f * s, 0.10f * s)
                path.lineTo(0.82f * s, 0.30f * s)
                path.lineTo(0.82f * s, 0.90f * s)
                path.lineTo(0.20f * s, 0.90f * s)
                path.close()
                path.moveTo(0.62f * s, 0.10f * s)
                path.lineTo(0.62f * s, 0.30f * s)
                path.lineTo(0.82f * s, 0.30f * s)
                line(0.32f, 0.52f, 0.70f, 0.52f)
                line(0.32f, 0.66f, 0.70f, 0.66f)
                line(0.32f, 0.80f, 0.58f, 0.80f)
            }
            "archive" -> {
                rect(0.12f, 0.24f, 0.88f, 0.86f)
                line(0.12f, 0.40f, 0.88f, 0.40f)
                rect(0.40f, 0.52f, 0.60f, 0.62f)
            }
            "apk" -> {
                rect(0.14f, 0.14f, 0.86f, 0.86f)
                line(0.50f, 0.32f, 0.50f, 0.68f)
                line(0.32f, 0.50f, 0.68f, 0.50f)
            }
            "font" -> {
                line(0.20f, 0.82f, 0.50f, 0.18f)
                line(0.50f, 0.18f, 0.80f, 0.82f)
                line(0.31f, 0.60f, 0.69f, 0.60f)
            }
            else -> {
                path.moveTo(0.24f * s, 0.12f * s)
                path.lineTo(0.64f * s, 0.12f * s)
                path.lineTo(0.80f * s, 0.28f * s)
                path.lineTo(0.80f * s, 0.88f * s)
                path.lineTo(0.24f * s, 0.88f * s)
                path.close()
            }
        }
        drawPath(path, tint, style = style)
    }
}
