@file:Suppress("PackageDirectoryMismatch")

package androidx.core.graphics

import kotlin.math.abs

/** The two conversions the Replay stories take from AndroidX. */
object ColorUtils {
    fun colorToHSL(color: Int, hsl: FloatArray) {
        val r = (color shr 16 and 0xFF) / 255f
        val g = (color shr 8 and 0xFF) / 255f
        val b = (color and 0xFF) / 255f
        val max = maxOf(r, g, b)
        val min = minOf(r, g, b)
        val spread = max - min
        val l = (max + min) / 2f
        val h = when {
            spread == 0f -> 0f
            max == r -> ((g - b) / spread) % 6f
            max == g -> (b - r) / spread + 2f
            else -> (r - g) / spread + 4f
        } * 60f
        hsl[0] = (h + 360f) % 360f
        hsl[1] = if (spread == 0f) 0f else spread / (1f - abs(2f * l - 1f))
        hsl[2] = l
    }

    fun HSLToColor(hsl: FloatArray): Int {
        val (h, s, l) = hsl
        val c = (1f - abs(2 * l - 1f)) * s
        val m = l - 0.5f * c
        val x = c * (1f - abs((h / 60f % 2f) - 1f))
        val (r, g, b) = when ((h.toInt() / 60) % 6) {
            0 -> Triple(c, x, 0f)
            1 -> Triple(x, c, 0f)
            2 -> Triple(0f, c, x)
            3 -> Triple(0f, x, c)
            4 -> Triple(x, 0f, c)
            else -> Triple(c, 0f, x)
        }
        fun channel(value: Float) = Math.round(255 * (value + m)).coerceIn(0, 255)
        return (0xFF shl 24) or (channel(r) shl 16) or (channel(g) shl 8) or channel(b)
    }
}
