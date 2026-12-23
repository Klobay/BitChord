package com.music.bitchord.desktop.shell

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.music.bitchord.ui.components.MiniPlayerPull
import com.music.bitchord.ui.player.PlayerDock
import kotlin.math.abs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import androidx.compose.runtime.snapshotFlow

/**
 * The phone's PlayerSheetMotion for a window: the same spring between the mini player and the full
 * player, the same pull and flick. The phone's drives a Material sheet in an Android window of its
 * own; here the player is a layer of this window, so its offset is all there is to move.
 */
@Stable
internal class PlayerMotion(
    private val scope: CoroutineScope,
    private val dock: PlayerDock,
    private val shown: () -> Boolean,
    private val setShown: (Boolean) -> Unit,
) : MiniPlayerPull {

    /** How far below fully open the player is, in pixels. */
    var offset by mutableFloatStateOf(0f)
        private set

    /** The least speed, in pixels a second, that counts as a flick. */
    var flingVelocity = 0f

    /** The player has been measured, and [PlayerDock.sheetTravel] is its height. */
    var laidOut by mutableStateOf(false)

    /** The window's height, for a pull that starts before the player was ever measured. */
    var windowHeight = 0f

    private var settle: Job? = null
    private var closing = false
    private var pulling = false
    private var pullStartNanos = 0L
    private var pullStartAt = 0f

    private fun travel(): Float = dock.sheetTravel.takeIf { it > 0f } ?: windowHeight

    fun open() {
        if (shown() && !closing) return
        settle?.cancel()
        if (!shown()) offset = travel()
        closing = false
        setShown(true)
        settle = scope.launch {
            withTimeoutOrNull(LAYOUT_WAIT_MS) { snapshotFlow { laidOut }.first { it } }
            slide(to = 0f)
        }
    }

    fun close() {
        if (!shown() || closing) return
        closing = true
        settle?.cancel()
        settle = scope.launch {
            slide(to = travel())
            gone()
        }
    }

    /** Opened or closed at once, for Reduce animation. */
    fun snap(open: Boolean) {
        settle?.cancel()
        closing = false
        offset = 0f
        setShown(open)
    }

    /** The mini player pulled up, or the open player pulled down. */
    override fun drag(delta: Float) {
        if (!pulling) {
            if (!shown()) {
                if (delta >= 0f) return
                offset = travel()
                setShown(true)
            }
            pulling = true
            closing = false
            pullStartAt = offset
            pullStartNanos = System.nanoTime()
        }
        settle?.cancel()
        offset = (offset + delta).coerceIn(0f, travel())
    }

    override fun release(velocity: Float) {
        if (!pulling) return
        pulling = false
        val seconds = (System.nanoTime() - pullStartNanos) / 1e9f
        val average = if (seconds > 0f) (offset - pullStartAt) / seconds else 0f
        val speed = if (abs(average) > abs(velocity)) average else velocity
        val open = if (abs(speed) >= flingVelocity) speed < 0f else offset < travel() / 2f
        closing = !open
        settle = scope.launch {
            slide(to = if (open) 0f else travel(), velocity = speed)
            if (!open) gone()
        }
    }

    private fun gone() {
        closing = false
        setShown(false)
        laidOut = false
    }

    private suspend fun slide(to: Float, velocity: Float = 0f) {
        val travel = travel()
        animate(
            initialValue = offset,
            targetValue = to,
            initialVelocity = velocity,
            animationSpec = spring(
                dampingRatio = Spring.DampingRatioNoBouncy,
                stiffness = SLIDE_STIFFNESS,
                visibilityThreshold = SLIDE_SETTLED_PX,
            ),
        ) { value, _ -> offset = value.coerceIn(0f, travel) }
        offset = to
    }
}


private const val LAYOUT_WAIT_MS = 300L

/** The phone's spring: critically damped, with about 0.45s of response. */
private const val SLIDE_STIFFNESS = 195f

/** Close enough to stop, in pixels. */
private const val SLIDE_SETTLED_PX = 0.5f
