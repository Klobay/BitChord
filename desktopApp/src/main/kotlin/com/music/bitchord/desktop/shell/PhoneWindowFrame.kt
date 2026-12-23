package com.music.bitchord.desktop.shell

import androidx.activity.compose.BackLayers
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.isBackPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.music.bitchord.desktop.DesktopPlatform
import com.music.bitchord.desktop.DesktopTitleBarDragArea
import com.music.bitchord.ui.components.TopBarContentHeight
import com.music.bitchord.desktop.DesktopWindowButtons
import com.music.bitchord.desktop.DesktopWindowMode
import com.music.bitchord.desktop.LocalDesktopWindowActions
import com.music.bitchord.ui.player.PlayerBack
import com.music.bitchord.ui.theme.LocalCaptionHeight
import kotlinx.coroutines.launch

/** What a phone has gestures and a status bar for and a window has keys and a caption for. */

/**
 * The keys the window answers whatever has the focus, asked of it by the window itself — a page
 * with nothing focused never sees a key.
 */
internal object PhoneKeyboard {
    @Volatile
    var handler: ((KeyEvent) -> Boolean)? = null

    /** What Space does, wherever nothing is being typed. */
    @Volatile
    var onSpace: (() -> Unit)? = null

    private val space = SpaceKey()

    fun handle(event: KeyEvent): Boolean {
        if (event.key == Key.Spacebar && event.type != KeyEventType.Unknown) {
            // Kept from the page: the button last clicked still has the focus, and would take it
            // for another click. A text field reads the character, which follows on its own.
            if (event.type == KeyEventType.KeyUp) space.released()
            return true
        }
        return handler?.invoke(event) == true
    }

    /** What the page left alone, so a character here is one no text field wanted. */
    fun handleUnclaimed(event: KeyEvent): Boolean {
        if (event.type != KeyEventType.Unknown || event.utf16CodePoint != ' '.code) return false
        if (space.typed()) onSpace?.invoke()
        return true
    }
}

/** A key held down repeats its character; only the first of them counts. */
internal class SpaceKey {
    private var held = false

    fun typed(): Boolean = !held.also { held = true }

    fun released() {
        held = false
    }
}

/** The keyboard and the mouse's back button, over [content]. */
@Composable
internal fun PhoneKeys(shell: PhoneShell, app: PhoneApp, content: @Composable () -> Unit) {
    val live by rememberUpdatedState(app)
    val close = LocalDesktopWindowActions.current?.close
    DisposableEffect(shell) {
        PhoneKeyboard.handler = { event -> event.type == KeyEventType.KeyDown && onKey(shell, live, event, close) }
        PhoneKeyboard.onSpace = { if (live.song != null) live.togglePlayPause() }
        onDispose {
            PhoneKeyboard.handler = null
            PhoneKeyboard.onSpace = null
        }
    }
    Box(
        Modifier
            .fillMaxSize()
            .pointerInput(shell) {
                awaitPointerEventScope {
                    while (true) {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        if (event.type == PointerEventType.Press && event.buttons.isBackPressed) back(shell)
                    }
                }
            },
    ) { content() }
}

private fun onKey(shell: PhoneShell, app: PhoneApp, event: KeyEvent, close: (() -> Unit)?): Boolean {
    // ⌘ where a Mac has it, Ctrl everywhere else.
    val command = if (DesktopPlatform.isMac) event.isMetaPressed else event.isCtrlPressed
    when {
        event.key == Key.MediaPlayPause -> if (app.song != null) app.togglePlayPause()
        event.key == Key.MediaNext -> app.next()
        event.key == Key.MediaPrevious -> app.previous()
        event.key == Key.F11 -> DesktopWindowMode.toggle()
        event.key == Key.DirectionLeft && event.isAltPressed -> back(shell)
        event.key == Key.Escape -> return back(shell)
        event.key == Key.F5 || (command && event.key == Key.R) -> refresh(shell, app)
        command && event.key == Key.F -> {
            shell.closePlayer()
            shell.selectTab(TAB_SEARCH)
        }
        command && event.key == Key.Comma -> shell.openSettings()
        command && event.key == Key.W && DesktopPlatform.isMac -> close?.invoke()
        else -> return false
    }
    return true
}

/** One layer at a time, innermost first, in the order Android's back reaches them. */
private fun back(shell: PhoneShell): Boolean {
    if (BackLayers.alerts.dispatch()) return true
    // A layer of the page under the open player is not the one being looked at.
    if (!shell.playerOpen && BackLayers.pages.dispatch()) return true
    if (shell.dismissTop()) return true
    if (shell.playerOpen) {
        if (!PlayerBack.dispatch()) shell.closePlayer()
        return true
    }
    if (!shell.canGoBack) return false
    shell.goBack()
    return true
}

/** What a pull on the page does on the phone, which a mouse has no way of making. */
private fun refresh(shell: PhoneShell, app: PhoneApp) {
    if (shell.playerOpen || shell.navigator.entries.isNotEmpty() || shell.pages.stack.isNotEmpty()) return
    when (shell.tab) {
        TAB_HOME -> app.loadHome()
        TAB_EXPLORE -> app.loadExplore()
        TAB_RADIO -> shell.scope.launch { shell.pages.loadMixes() }
        TAB_LIBRARY -> app.loadLibrary()
    }
}

/** How much of the window's top its caption takes; the pages keep clear of it as of a status bar. */
@Composable
internal fun captionHeight(): Dp = LocalCaptionHeight.current

@Composable
internal fun windowCaptionHeight(): Dp {
    val fullScreen by DesktopWindowMode.fullScreen.collectAsState()
    return if (!DesktopPlatform.drawsOwnWindowFrame || fullScreen) 0.dp else CAPTION_HEIGHT
}

/** The room the window's own buttons take of a bar they stand in. */
internal fun captionButtonsWidth(): Dp = if (DesktopPlatform.isMac) MAC_BUTTONS_WIDTH else CAPTION_BUTTON_WIDTH * 3

/** The strip over everything that moves the window and closes it. */
@Composable
internal fun BoxScope.WindowCaption(ink: Color, buttonsOnly: Boolean) {
    val height = captionHeight()
    if (height == 0.dp) return
    // Over the long top bar only the buttons: the bar itself is what moves the window.
    if (buttonsOnly) {
        Box(Modifier.height(TopBarContentHeight).align(if (DesktopPlatform.isMac) Alignment.TopStart else Alignment.TopEnd)) {
            if (DesktopPlatform.isMac) DesktopWindowButtons(Modifier.align(Alignment.Center)) else WindowsButtons(ink, Modifier)
        }
        return
    }
    DesktopTitleBarDragArea(Modifier.fillMaxWidth().height(height)) {
        Box(Modifier.fillMaxSize()) {
            if (DesktopPlatform.isMac) {
                DesktopWindowButtons(Modifier.align(Alignment.CenterStart))
            } else {
                WindowsButtons(ink, Modifier.align(Alignment.CenterEnd))
            }
        }
    }
}

@Composable
private fun WindowsButtons(ink: Color, modifier: Modifier) {
    val actions = LocalDesktopWindowActions.current ?: return
    val maximized by DesktopWindowMode.maximized.collectAsState()
    Row(modifier.fillMaxHeight()) {
        CaptionButton("Minimize", ink, onClick = actions.minimize) { colour ->
            val reach = GLYPH_REACH.toPx()
            drawLine(colour, Offset(center.x - reach, center.y), Offset(center.x + reach, center.y), HAIRLINE.toPx())
        }
        CaptionButton(if (maximized) "Restore" else "Maximize", ink, onClick = actions.toggleMaximize) { colour ->
            val side = GLYPH_REACH.toPx() * 2f
            val stroke = Stroke(HAIRLINE.toPx())
            val corner = Offset(center.x - side / 2f, center.y - side / 2f)
            if (maximized) {
                val shift = 2.dp.toPx()
                drawRect(colour, corner + Offset(0f, shift), Size(side - shift, side - shift), style = stroke)
                drawLine(colour, corner + Offset(shift, 0f), corner + Offset(side, 0f), HAIRLINE.toPx())
                drawLine(colour, corner + Offset(side, 0f), corner + Offset(side, side - shift), HAIRLINE.toPx())
            } else {
                drawRect(colour, corner, Size(side, side), style = stroke)
            }
        }
        CaptionButton("Close", ink, onClick = actions.close, danger = true) { colour ->
            val reach = GLYPH_REACH.toPx()
            val line = HAIRLINE.toPx()
            drawLine(colour, center + Offset(-reach, -reach), center + Offset(reach, reach), line, StrokeCap.Round)
            drawLine(colour, center + Offset(reach, -reach), center + Offset(-reach, reach), line, StrokeCap.Round)
        }
    }
}

@Composable
private fun CaptionButton(
    label: String,
    ink: Color,
    onClick: () -> Unit,
    danger: Boolean = false,
    glyph: DrawScope.(Color) -> Unit,
) {
    val interaction = remember { MutableInteractionSource() }
    val hovered by interaction.collectIsHoveredAsState()
    Box(
        Modifier
            .width(CAPTION_BUTTON_WIDTH)
            .fillMaxHeight()
            .hoverable(interaction)
            .clickable(interactionSource = interaction, indication = null, onClick = onClick)
            .semantics { contentDescription = label }
            .background(
                when {
                    !hovered -> Color.Transparent
                    danger -> CLOSE_RED
                    else -> ink.copy(alpha = 0.1f)
                },
            )
            .drawBehind { glyph(if (hovered && danger) Color.White else ink) },
    )
}

// Windows' own caption, which is what makes these read as the window's controls.
private val CAPTION_HEIGHT = 32.dp
private val CAPTION_BUTTON_WIDTH = 46.dp
private val MAC_BUTTONS_WIDTH = 72.dp
private val GLYPH_REACH = 5.dp
private val HAIRLINE = 1.dp
private val CLOSE_RED = Color(0xFFC42B1C)
