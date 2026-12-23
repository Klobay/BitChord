package com.music.bitchord.ui.graphics

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.IntSize
import kotlin.math.roundToInt

/**
 * Whether a frame of anything is a frame of the whole window, as Compose draws on a computer: a
 * layer there is the drawing in it and not a picture of it, so an effect on one is worked out again
 * every time any other thing in the window moves. Android keeps the picture.
 */
expect val redrawsWholeWindow: Boolean

/** Draws something soft at a tenth of its size and stretches the picture back over the place. */
class SmallCanvas {
    private val scope = CanvasDrawScope()
    private var image: ImageBitmap? = null
    private var canvas: Canvas? = null

    fun draw(target: DrawScope, block: DrawScope.() -> Unit) {
        val width = (target.size.width / SHRINK).roundToInt().coerceAtLeast(MIN_SIDE)
        val height = (target.size.height / SHRINK).roundToInt().coerceAtLeast(MIN_SIDE)
        val image = image?.takeIf { it.width == width && it.height == height }
            ?: ImageBitmap(width, height).also {
                image = it
                canvas = Canvas(it)
            }
        val size = Size(width.toFloat(), height.toFloat())
        scope.draw(Density(target.density / SHRINK, target.fontScale), target.layoutDirection, canvas!!, size) {
            drawRect(Color.Transparent, blendMode = BlendMode.Clear)
            block()
        }
        target.drawImage(
            image,
            dstSize = IntSize(target.size.width.roundToInt(), target.size.height.roundToInt()),
            filterQuality = FilterQuality.Low,
        )
    }

    private companion object {
        const val SHRINK = 10f

        /** Enough of a picture for a small card's colours to stay round. */
        const val MIN_SIDE = 24
    }
}
