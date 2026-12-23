package com.music.bitchord.desktop.shell

import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import com.music.bitchord.ui.navigation.AppDestination

/** How a page is left for another. */
internal enum class PageMove { NONE, TAB_LEFT, TAB_RIGHT, OPEN, CLOSE }

/**
 * Tabs move the way the tab bar goes; a page opened from another rises over it, and going back
 * lowers it again. [depth] is how many pages lie under one.
 */
internal fun pageMove(from: AppDestination, to: AppDestination, wasDepth: Int, depth: Int, still: Boolean): PageMove =
    when {
        still || from.key == to.key -> PageMove.NONE
        from is AppDestination.Tab && to is AppDestination.Tab ->
            if (to.index > from.index) PageMove.TAB_RIGHT else PageMove.TAB_LEFT
        to is AppDestination.Tab || depth < wasDepth -> PageMove.CLOSE
        else -> PageMove.OPEN
    }

/** [travel] is how far a page moves, in pixels: a nudge that says where it came from, not a journey. */
internal fun PageMove.transform(travel: Int): ContentTransform = when (this) {
    PageMove.NONE -> EnterTransition.None togetherWith ExitTransition.None
    PageMove.TAB_LEFT -> arrive() + slideInHorizontally(tween(ARRIVE_MS, easing = SETTLE)) { -travel } togetherWith leave()
    PageMove.TAB_RIGHT -> arrive() + slideInHorizontally(tween(ARRIVE_MS, easing = SETTLE)) { travel } togetherWith leave()
    PageMove.OPEN -> arrive() + slideInVertically(tween(ARRIVE_MS, easing = SETTLE)) { travel } togetherWith leave()
    PageMove.CLOSE -> arrive() togetherWith
        leave() + slideOutVertically(tween(LEAVE_MS)) { travel / 2 }
}

private fun arrive() = fadeIn(tween(FADE_MS))
private fun leave() = fadeOut(tween(LEAVE_MS))

private val SETTLE = CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)
private const val ARRIVE_MS = 380
private const val FADE_MS = 200
private const val LEAVE_MS = 120
