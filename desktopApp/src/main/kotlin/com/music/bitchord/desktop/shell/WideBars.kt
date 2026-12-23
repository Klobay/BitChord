package com.music.bitchord.desktop.shell

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.music.bitchord.R
import com.music.bitchord.data.model.Song
import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.data.settings.LastPlayerScreen
import com.music.bitchord.desktop.DesktopPlatform
import com.music.bitchord.desktop.DesktopPlayerSettings
import com.music.bitchord.desktop.DesktopTitleBarDragArea
import com.music.bitchord.sharedui.resources.Res
import com.music.bitchord.sharedui.resources.open_lyrics
import com.music.bitchord.ui.components.BottomTab
import com.music.bitchord.ui.components.ExplicitSongTitle
import com.music.bitchord.ui.components.FLOATING_BAR_MAX_WIDTH
import com.music.bitchord.ui.components.FadingLine
import com.music.bitchord.ui.components.LocalSearchFieldOnSurface
import com.music.bitchord.ui.components.MiniPlayerArtwork
import com.music.bitchord.ui.components.QueueActionNoticeHost
import com.music.bitchord.ui.components.TopBarContentHeight
import com.music.bitchord.ui.components.optimizedHazeEffect
import com.music.bitchord.ui.components.playerDockArt
import com.music.bitchord.ui.icons.BitChordIcons
import com.music.bitchord.ui.player.PlayerPlatform
import com.music.bitchord.ui.player.PlayerPlayPauseGlyph
import com.music.bitchord.ui.player.PlayerSkipGlyph
import com.music.bitchord.ui.player.rememberMiniAutoMixArtwork
import com.music.bitchord.ui.player.rememberPlayerPlayPauseMotion
import com.music.bitchord.ui.player.rememberPlayerSkipMotion
import dev.chrisbanes.haze.HazeState
import dev.chrisbanes.haze.HazeStyle
import dev.chrisbanes.haze.HazeTint
import kotlinx.coroutines.launch
import org.jetbrains.compose.resources.stringResource as sharedString

/*
 * The bars of a window wide enough to be a computer's rather than a phone's: the tabs in one long
 * bar across the top, which is the window's title bar too, and the playing song in another across
 * the bottom. A narrower window keeps the phone's floating bars — see [PhoneBottomBars].
 */

/** The least width that has room for the tabs between the page's own buttons. */
internal val WIDE_WINDOW = 900.dp

/** The search field's own row of the top bar, on the Search tab. */
internal val WIDE_SEARCH_ROW = 56.dp

/** The room a page leaves at its foot, with and without a song in the player bar. */
internal fun wideBottomPadding(playing: Boolean): Dp = if (playing) PLAYER_BAR_HEIGHT + 24.dp else 32.dp

/** Thinner than the phone's bars: these are long enough for the colour behind them to be worth seeing. */
private fun barFrost(color: Color) = HazeStyle(
    backgroundColor = color,
    tints = listOf(HazeTint(color.copy(alpha = 0.5f))),
    blurRadius = 28.dp,
    noiseFactor = 0.08f,
)

/** The blur both bars are made of; a click on an empty part of one stops at it. */
@Composable
private fun Modifier.barSurface(haze: HazeState, color: Color): Modifier {
    val reduceBlur by AppSettings.reduceDynamicBlur.collectAsState()
    return this
        .then(
            if (reduceBlur) Modifier.background(color) else Modifier.optimizedHazeEffect(haze, barFrost(color)),
        )
        .pointerInput(Unit) { detectTapGestures {} }
}

@Composable
private fun BarHairline(modifier: Modifier) = HorizontalDivider(
    modifier = modifier,
    thickness = 0.5.dp,
    color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.12f),
)

// ── The tabs ──

@Composable
internal fun BoxScope.WideTopBar(
    glass: PhoneGlass,
    pageColor: Color,
    tabs: List<BottomTab>,
    selected: Int,
    onSelect: (Int) -> Unit,
    onBack: (() -> Unit)?,
    /** What the window's own buttons take of the bar's end. */
    captionInset: Dp,
    search: (@Composable () -> Unit)?,
    actions: @Composable () -> Unit,
) {
    Box(Modifier.align(Alignment.TopCenter).fillMaxWidth().barSurface(glass.haze, pageColor)) {
        Column {
            Box(Modifier.fillMaxWidth().height(TopBarContentHeight)) {
                DesktopTitleBarDragArea(Modifier.fillMaxSize())
                BarSlots(
                    start = {
                        Row(
                            Modifier.padding(start = if (DesktopPlatform.isMac) captionInset + 8.dp else 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            if (onBack == null) {
                                Icon(
                                    painterResource(R.drawable.ic_logo),
                                    contentDescription = null,
                                    tint = MaterialTheme.colorScheme.onSurface,
                                    modifier = Modifier.padding(start = 10.dp).height(22.dp).aspectRatio(LOGO_ASPECT),
                                )
                            } else {
                                IconButton(onClick = onBack) {
                                    Icon(
                                        Icons.AutoMirrored.Rounded.ArrowBack,
                                        stringResource(R.string.back),
                                        tint = MaterialTheme.colorScheme.onSurface,
                                    )
                                }
                            }
                        }
                    },
                    middle = { WideTabs(tabs, selected, labels = true, onSelect) },
                    // For a language whose words don't fit beside the page's buttons.
                    middleShort = { WideTabs(tabs, selected, labels = false, onSelect) },
                    end = {
                        Row(
                            Modifier.padding(end = if (DesktopPlatform.isMac) 8.dp else captionInset + 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) { actions() }
                    },
                )
            }
            if (search != null) {
                Box(Modifier.fillMaxWidth().height(WIDE_SEARCH_ROW), contentAlignment = Alignment.TopCenter) {
                    Box(
                        Modifier
                            .padding(horizontal = 16.dp)
                            .widthIn(max = SEARCH_FIELD_MAX_WIDTH)
                            .fillMaxWidth()
                            .height(44.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.10f)),
                    ) { CompositionLocalProvider(LocalSearchFieldOnSurface provides true, content = search) }
                }
            }
        }
        BarHairline(Modifier.align(Alignment.BottomCenter))
    }
}

/** [middle] in the middle of the window, or as near it as the two ends leave room for. */
@Composable
private fun BarSlots(
    start: @Composable () -> Unit,
    middle: @Composable () -> Unit,
    middleShort: @Composable () -> Unit,
    end: @Composable () -> Unit,
) {
    Layout(
        contents = listOf(start, middle, middleShort, end),
        modifier = Modifier.fillMaxSize(),
    ) { (startSlot, middleSlot, shortSlot, endSlot), constraints ->
        val loose = constraints.copy(minWidth = 0, minHeight = 0)
        val left = startSlot.map { it.measure(loose) }.maxOfOrNull { it.width to it }
        val right = endSlot.map { it.measure(loose) }.maxOfOrNull { it.width to it }
        val room = constraints.maxWidth - (left?.first ?: 0) - (right?.first ?: 0)
        val full = middleSlot.first().measure(loose)
        val tabs = if (full.width <= room) full else shortSlot.first().measure(loose)
        layout(constraints.maxWidth, constraints.maxHeight) {
            fun centred(height: Int) = (constraints.maxHeight - height) / 2
            left?.second?.let { it.place(0, centred(it.height)) }
            right?.second?.let { it.place(constraints.maxWidth - it.width, centred(it.height)) }
            val from = left?.first ?: 0
            val x = ((constraints.maxWidth - tabs.width) / 2).coerceIn(from, maxOf(from, from + room - tabs.width))
            tabs.place(x, centred(tabs.height))
        }
    }
}

private fun <T> List<T>.maxOfOrNull(pair: (T) -> Pair<Int, T>): Pair<Int, T>? = firstOrNull()?.let(pair)

@Composable
private fun WideTabs(tabs: List<BottomTab>, selected: Int, labels: Boolean, onSelect: (Int) -> Unit) {
    val reduceMotion by AppSettings.reduceAnimation.collectAsState()
    val ink = MaterialTheme.colorScheme.onSurface
    // Where each tab is, as its left and right edge, for the highlight that slides between them.
    val places = remember(tabs.size) { mutableStateListOf(*Array(tabs.size) { Offset.Zero }) }
    val slide: AnimationSpec<Float> =
        if (reduceMotion) snap() else spring(dampingRatio = 0.82f, stiffness = 420f)
    val place = places.getOrElse(selected) { Offset.Zero }
    val laidOut = place != Offset.Zero
    val left = remember(laidOut) { Animatable(place.x) }
    val right = remember(laidOut) { Animatable(place.y) }
    LaunchedEffect(place, slide) {
        launch { left.animateTo(place.x, slide) }
        launch { right.animateTo(place.y, slide) }
    }
    Row(
        Modifier.drawBehind {
            if (right.value > left.value) {
                drawRoundRect(
                    ink.copy(alpha = 0.14f),
                    Offset(left.value, 0f),
                    Size(right.value - left.value, size.height),
                    CornerRadius(TAB_CORNER.toPx()),
                )
            }
        },
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        tabs.forEachIndexed { index, tab ->
            val on = index == selected
            val interaction = remember { MutableInteractionSource() }
            val hovered by interaction.collectIsHoveredAsState()
            val fade: AnimationSpec<Float> = if (reduceMotion) snap() else tween(BAR_FADE_MS)
            val tint = ink.copy(alpha = animateFloatAsState(if (on || hovered) 1f else 0.72f, fade).value)
            val wash = animateFloatAsState(if (hovered && !on) 0.07f else 0f, fade)
            Row(
                Modifier
                    .onPlaced {
                        val x = it.positionInParent().x
                        places[index] = Offset(x, x + it.size.width)
                    }
                    .height(36.dp)
                    .clip(RoundedCornerShape(TAB_CORNER))
                    .drawBehind { drawRect(ink.copy(alpha = wash.value)) }
                    .clickable(interaction, indication = null, role = Role.Tab) { onSelect(index) }
                    .semantics(mergeDescendants = true) {
                        this.selected = on
                        if (!labels) contentDescription = tab.label
                    }
                    .padding(horizontal = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(tab.icon, contentDescription = null, tint = tint, modifier = Modifier.size(19.dp))
                if (labels) {
                    Spacer(Modifier.width(8.dp))
                    Text(
                        tab.label,
                        style = MaterialTheme.typography.labelLarge,
                        fontWeight = FontWeight.SemiBold,
                        color = tint,
                        maxLines = 1,
                    )
                }
            }
        }
    }
}

// ── The player ──

@Composable
internal fun BoxScope.WidePlayerBar(shell: PhoneShell, app: PhoneApp, glass: PhoneGlass, pageColor: Color) {
    Column(
        Modifier.align(Alignment.BottomCenter).fillMaxWidth(),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(Modifier.widthIn(max = FLOATING_BAR_MAX_WIDTH)) { QueueActionNoticeHost(shell.notice) }
        val reduceMotion by AppSettings.reduceAnimation.collectAsState()
        // The song last playing, for the bar to show while it goes.
        var last by remember { mutableStateOf(app.song) }
        app.song?.let { last = it }
        AnimatedVisibility(
            visible = app.song != null,
            enter = if (reduceMotion) EnterTransition.None else slideInVertically(tween(BAR_SLIDE_MS)) { it },
            exit = if (reduceMotion) ExitTransition.None else slideOutVertically(tween(BAR_SLIDE_MS)) { it },
        ) {
            val song = last ?: return@AnimatedVisibility
            PlayerBar(shell, app, song, glass, pageColor)
        }
    }
}

@Composable
private fun PlayerBar(shell: PhoneShell, app: PhoneApp, song: Song, glass: PhoneGlass, pageColor: Color) {
    Box(Modifier.fillMaxWidth().height(PLAYER_BAR_HEIGHT).barSurface(glass.haze, pageColor)) {
        Row(
            Modifier.fillMaxSize().padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            NowPlaying(shell, app, song, Modifier.weight(1f).fillMaxHeight())
            Column(
                Modifier.weight(1.5f, fill = false).widthIn(max = TRANSPORT_MAX_WIDTH).padding(horizontal = 16.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                BarTransport(shell, app)
                BarScrubber(shell, app)
            }
            BarExtras(shell, app, Modifier.weight(1f))
        }
        BarHairline(Modifier.align(Alignment.TopCenter))
    }
}

/** The song, which opens the player and is where its artwork comes from and goes back to. */
@Composable
private fun NowPlaying(shell: PhoneShell, app: PhoneApp, song: Song, modifier: Modifier) {
    val artwork = rememberMiniAutoMixArtwork(app.song, app.queue, app.queueIndex)
    val reduceMotion by AppSettings.reduceAnimation.collectAsState()
    Row(
        modifier.clickable(interactionSource = null, indication = null, onClick = shell::openPlayer),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier
                .size(48.dp)
                .playerDockArt(shell.dock, ART_CORNER)
                .clip(RoundedCornerShape(ART_CORNER))
                .background(MaterialTheme.colorScheme.surfaceVariant),
        ) { MiniPlayerArtwork(song, artwork) }
        Spacer(Modifier.width(12.dp))
        AnimatedContent(
            targetState = song,
            contentKey = { it.videoId },
            transitionSpec = {
                if (reduceMotion) {
                    EnterTransition.None togetherWith ExitTransition.None
                } else {
                    fadeIn(tween(220, delayMillis = 60)) + slideInVertically(tween(280)) { it / 3 } togetherWith
                        fadeOut(tween(110))
                }.using(SizeTransform(clip = false) { _, _ -> snap() })
            },
            contentAlignment = Alignment.CenterStart,
            modifier = Modifier.weight(1f, fill = false),
        ) { shown ->
            Column {
                ExplicitSongTitle(
                    song = shown,
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onBackground,
                    badgeColor = MaterialTheme.colorScheme.onSurfaceVariant,
                    fadeOverflow = true,
                )
                FadingLine(
                    text = shown.artist,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun BarTransport(shell: PhoneShell, app: PhoneApp) {
    val reduceMotion by AppSettings.reduceAnimation.collectAsState()
    val active = !shell.playerOpen
    val ink = MaterialTheme.colorScheme.onBackground
    val skipInk = ink.copy(alpha = if (app.controlsLocked) 0.3f else 1f)
    val back = rememberPlayerSkipMotion(active, reduceMotion)
    val forward = rememberPlayerSkipMotion(active, reduceMotion)
    val playPause = rememberPlayerPlayPauseMotion(app.isPlaying, active && !app.isLoading, reduceMotion)
    Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(
            onClick = {
                back.onTap()
                app.previous()
            },
            enabled = !app.controlsLocked,
            modifier = Modifier.size(36.dp),
        ) {
            PlayerSkipGlyph(back, stringResource(R.string.widget_previous), skipInk, Modifier.size(22.dp), previous = true)
        }
        Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) {
            if (app.isLoading) {
                CircularProgressIndicator(color = ink, strokeWidth = 2.dp, modifier = Modifier.size(20.dp))
            } else {
                IconButton(
                    onClick = {
                        playPause.onTap()
                        app.togglePlayPause()
                    },
                    modifier = Modifier.size(36.dp),
                ) {
                    PlayerPlayPauseGlyph(
                        motion = playPause,
                        play = Icons.Rounded.PlayArrow,
                        pause = Icons.Rounded.Pause,
                        playPainter = rememberVectorPainter(Icons.Rounded.PlayArrow),
                        pausePainter = rememberVectorPainter(Icons.Rounded.Pause),
                        contentDescription = stringResource(if (app.isPlaying) R.string.pause else R.string.play),
                        tint = ink,
                        modifier = Modifier.size(32.dp),
                    )
                }
            }
        }
        IconButton(
            onClick = {
                forward.onTap()
                app.next()
            },
            enabled = !app.controlsLocked,
            modifier = Modifier.size(36.dp),
        ) {
            PlayerSkipGlyph(forward, stringResource(R.string.widget_next), skipInk, Modifier.size(22.dp))
        }
    }
}

@Composable
private fun BarScrubber(shell: PhoneShell, app: PhoneApp) {
    var held by remember { mutableStateOf<Float?>(null) }
    val duration by rememberUpdatedState(app.durationMs)
    val position by rememberUpdatedState(app.position)
    val fraction: () -> Float = {
        held ?: if (duration > 0) (position.positionMs.toFloat() / duration).coerceIn(0f, 1f) else 0f
    }
    // Once a second, however often the playhead reports.
    val second by remember { derivedStateOf { (fraction() * duration / 1000f).toLong() } }
    Row(verticalAlignment = Alignment.CenterVertically) {
        BarTime(second, TextAlign.End)
        BarSlider(
            value = fraction,
            label = "Seek",
            onChange = { held = it },
            onFinished = {
                held = null
                if (duration > 0) shell.seek((it * duration).toLong())
            },
            modifier = Modifier.weight(1f).padding(horizontal = 10.dp),
        )
        BarTime(duration / 1000, TextAlign.Start)
    }
}

@Composable
private fun BarTime(seconds: Long, align: TextAlign) = Text(
    clock(seconds),
    style = MaterialTheme.typography.labelSmall,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    textAlign = align,
    maxLines = 1,
    modifier = Modifier.widthIn(min = 34.dp),
)

internal fun clock(seconds: Long): String {
    val s = seconds.coerceAtLeast(0)
    val rest = (s % 60).toString().padStart(2, '0')
    return if (s < 3600) "${s / 60}:$rest" else "${s / 3600}:${(s / 60 % 60).toString().padStart(2, '0')}:$rest"
}

/** Lyrics, the queue and the volume. */
@Composable
private fun BarExtras(shell: PhoneShell, app: PhoneApp, modifier: Modifier) {
    val volume = PlayerPlatform.host.volume
    val level by volume.level.collectAsState()
    // What Mute gives back.
    var before by remember { mutableFloatStateOf(1f) }
    fun open(screen: LastPlayerScreen) {
        DesktopPlayerSettings.setLastPlayerScreen(screen)
        shell.openPlayer()
    }
    Row(modifier, horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
        BarButton(BitChordIcons.LyricsQuote, sharedString(Res.string.open_lyrics)) { open(LastPlayerScreen.LYRICS) }
        BarButton(BitChordIcons.Queue, stringResource(R.string.queue)) { open(LastPlayerScreen.QUEUE) }
        Spacer(Modifier.width(4.dp))
        BarButton(
            if (level > 0f) Icons.AutoMirrored.Rounded.VolumeUp else Icons.AutoMirrored.Rounded.VolumeOff,
            "Mute",
        ) {
            if (level > 0f) {
                before = level
                volume.set(0f)
            } else {
                volume.set(before)
            }
        }
        BarSlider(
            value = { level },
            label = "Volume",
            onChange = volume::set,
            onFinished = volume::set,
            modifier = Modifier.width(VOLUME_WIDTH).padding(start = 4.dp),
        )
    }
}

@Composable
private fun BarButton(icon: ImageVector, label: String, onClick: () -> Unit) {
    IconButton(onClick = onClick, modifier = Modifier.size(38.dp)) {
        Icon(icon, label, tint = MaterialTheme.colorScheme.onSurface, modifier = Modifier.size(20.dp))
    }
}

/** A thin line with a handle that shows under the mouse. Clicking anywhere on it goes there. */
@Composable
private fun BarSlider(
    value: () -> Float,
    label: String,
    onChange: (Float) -> Unit,
    onFinished: (Float) -> Unit,
    modifier: Modifier,
) {
    val change by rememberUpdatedState(onChange)
    val finish by rememberUpdatedState(onFinished)
    val interaction = remember { MutableInteractionSource() }
    val hovered by interaction.collectIsHoveredAsState()
    var dragging by remember { mutableStateOf(false) }
    val ink = MaterialTheme.colorScheme.onSurface
    val reduceMotion by AppSettings.reduceAnimation.collectAsState()
    val handle = animateFloatAsState(
        if (dragging) 1.25f else if (hovered) 1f else 0f,
        if (reduceMotion) snap() else spring(dampingRatio = 0.7f, stiffness = 900f),
    )
    Box(
        modifier
            .height(20.dp)
            .hoverable(interaction)
            .semantics { contentDescription = label }
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    down.consume()
                    var at = (down.position.x / size.width).coerceIn(0f, 1f)
                    dragging = true
                    change(at)
                    horizontalDrag(down.id) {
                        it.consume()
                        at = (it.position.x / size.width).coerceIn(0f, 1f)
                        change(at)
                    }
                    dragging = false
                    finish(at)
                }
            }
            .drawBehind {
                val line = 4.dp.toPx()
                val from = line / 2f
                val to = size.width - line / 2f
                val x = from + (to - from) * value().coerceIn(0f, 1f)
                drawLine(ink.copy(alpha = 0.18f), Offset(from, center.y), Offset(to, center.y), line, StrokeCap.Round)
                drawLine(ink, Offset(from, center.y), Offset(x, center.y), line, StrokeCap.Round)
                if (handle.value > 0f) drawCircle(ink, 6.dp.toPx() * handle.value, Offset(x, center.y))
            },
    )
}

private val PLAYER_BAR_HEIGHT = 76.dp
private val TRANSPORT_MAX_WIDTH = 640.dp
private val SEARCH_FIELD_MAX_WIDTH = 720.dp
private val VOLUME_WIDTH = 116.dp
private val ART_CORNER = 7.dp
private val TAB_CORNER = 9.dp
private const val BAR_FADE_MS = 150
private const val BAR_SLIDE_MS = 260

/** ic_logo's viewport, 730 x 484. */
private const val LOGO_ASPECT = 730f / 484f
