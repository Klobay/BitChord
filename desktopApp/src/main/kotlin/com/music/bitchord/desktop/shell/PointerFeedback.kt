package com.music.bitchord.desktop.shell

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.interaction.HoverInteraction
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.requireLayoutCoordinates
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import com.music.bitchord.data.settings.AppSettings
import kotlinx.coroutines.launch

/**
 * What the phone's cards and rows do under a mouse, in place of the ripple a finger gets: a card
 * lifts towards the pointer and dips when pressed, and a row, too long for that to show, is washed
 * with [ink]. Everything clickable that doesn't ask for something else has it.
 */
internal data class PointerFeedback(private val ink: Color) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode =
        PointerFeedbackNode(interactionSource, ink)
}

/** Whether something of this size is lifted rather than washed. */
internal fun Density.lifts(size: Size): Boolean =
    size.height >= CARD_LEAST_HEIGHT.toPx() && size.width <= size.height * CARD_WIDEST

private class PointerFeedbackNode(
    private val interactions: InteractionSource,
    private val ink: Color,
) : Modifier.Node(), DrawModifierNode {
    private val hover = Animatable(0f)
    private val press = Animatable(0f)

    override fun onAttach() {
        coroutineScope.launch {
            var over = 0
            var down = 0
            interactions.interactions.collect {
                when (it) {
                    is HoverInteraction.Enter -> over++
                    is HoverInteraction.Exit -> over--
                    is PressInteraction.Press -> down++
                    is PressInteraction.Release, is PressInteraction.Cancel -> down--
                    else -> return@collect
                }
                val hovered = if (over > 0) 1f else 0f
                val pressed = if (down > 0) 1f else 0f
                if (hover.targetValue != hovered) launch { hover.animateTo(hovered, still ?: HOVER) }
                if (press.targetValue != pressed) launch { press.animateTo(pressed, still ?: PRESS) }
            }
        }
    }

    private val still: AnimationSpec<Float>?
        get() = if (AppSettings.reduceAnimation.value) snap() else null

    override fun ContentDrawScope.draw() {
        val over = hover.value
        val down = press.value
        if (over == 0f && down == 0f) {
            drawContent()
        } else if (lifts(size) && !AppSettings.reduceAnimation.value) {
            val grown = (LIFT.toPx() * over - DIP.toPx() * down) / size.maxDimension
            scale(1f + grown) { this@draw.drawContent() }
        } else {
            // A row that runs the width of the window has its wash held off the edge.
            val inset = if (requireLayoutCoordinates().positionInRoot().x < 1f) EDGE.toPx() else 0f
            drawRoundRect(
                color = ink.copy(alpha = HOVER_WASH * over + PRESS_WASH * down),
                topLeft = Offset(inset, 0f),
                size = Size(size.width - 2 * inset, size.height),
                cornerRadius = CornerRadius(WASH_CORNER.toPx()),
            )
            drawContent()
        }
    }
}

private val HOVER: AnimationSpec<Float> = tween(160)
private val PRESS: AnimationSpec<Float> = spring(dampingRatio = 0.6f, stiffness = 700f)
private val LIFT = 8.dp
private val DIP = 11.dp
private val EDGE = 8.dp
private val WASH_CORNER = 10.dp
private val CARD_LEAST_HEIGHT = 96.dp
private const val CARD_WIDEST = 3f
private const val HOVER_WASH = 0.07f
private const val PRESS_WASH = 0.06f
