package com.music.bitchord.desktop.shell

import com.music.bitchord.ui.theme.LocalCaptionHeight
import androidx.compose.ui.graphics.Color
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.EnterExitState
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.LocalOverscrollFactory
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.data.settings.ThemeMode
import com.music.bitchord.desktop.DesktopWindowVisibility
import com.music.bitchord.ui.components.LocalAppBackdrop
import com.music.bitchord.ui.components.LocalLiquidGlassEnabled
import com.music.bitchord.ui.components.LocalPlayingBarsMotion
import com.music.bitchord.ui.screens.LocalArtworkMotion
import com.music.bitchord.ui.components.backdrop.backdrops.LayerBackdrop
import com.music.bitchord.ui.components.backdrop.backdrops.SnapshotBackdrop
import com.music.bitchord.ui.components.backdrop.backdrops.layerBackdrop
import com.music.bitchord.ui.components.backdrop.backdrops.rememberLayerBackdrop
import com.music.bitchord.ui.components.backdrop.backdrops.rememberSnapshotBackdrop
import com.music.bitchord.ui.components.backdrop.backdrops.snapshotBackdropSource
import com.music.bitchord.ui.components.floatingtabbar.FloatingTabBarScrollConnection
import com.music.bitchord.ui.components.floatingtabbar.rememberFloatingTabBarScrollConnection
import com.music.bitchord.ui.components.isGlassSupported
import com.music.bitchord.ui.components.topBarContentPadding
import com.music.bitchord.ui.navigation.AppDestination
import com.music.bitchord.ui.player.LocalPlayerControlsTogether
import com.music.bitchord.ui.screens.LocalReleaseHeaderBeside
import com.music.bitchord.ui.theme.BitChordTheme
import com.music.bitchord.ui.utils.rememberIosOverscrollFactory
import dev.chrisbanes.haze.HazeState
import dev.chrisbanes.haze.hazeSource
import kotlinx.coroutines.delay

/** What the bars, the menus and the player draw their glass and their blur from. */
internal class PhoneGlass(
    val haze: HazeState,
    val appBackdrop: LayerBackdrop,
    val pageBackdrop: SnapshotBackdrop,
    val barScroll: FloatingTabBarScrollConnection,
    /** The bars are liquid glass rather than the frosted cards. */
    val active: Boolean,
    /** The glass refracts the page behind it, rather than only standing over it. */
    val samples: Boolean,
)

/** The phone's app in a window: the same theme, pages, bars, menus and player, and nothing of its own. */
@Composable
internal fun PhoneWindow(shell: PhoneShell, app: PhoneApp) {
    shell.app = app
    val themeMode by AppSettings.themeMode.collectAsState()
    val font by AppSettings.appFont.collectAsState()
    val liquidGlass by AppSettings.liquidGlass.collectAsState()
    val dark = when (themeMode) {
        ThemeMode.LIGHT -> false
        ThemeMode.DARK -> true
        ThemeMode.SYSTEM -> androidx.compose.foundation.isSystemInDarkTheme()
    }
    BitChordTheme(darkTheme = dark, font = font) {
        val background = MaterialTheme.colorScheme.background
        val paintBackdrop: ContentDrawScope.() -> Unit = remember(background) {
            {
                drawRect(background)
                drawContent()
            }
        }
        val appBackdrop = rememberLayerBackdrop(onDraw = paintBackdrop)
        val ink = MaterialTheme.colorScheme.onSurface
        CompositionLocalProvider(
            LocalIndication provides remember(ink) { PointerFeedback(ink) },
            LocalOverscrollFactory provides rememberIosOverscrollFactory(),
            LocalLiquidGlassEnabled provides liquidGlass,
            LocalAppBackdrop provides appBackdrop,
            LocalCaptionHeight provides windowCaptionHeight(),
            LocalPlayerControlsTogether provides true,
            LocalReleaseHeaderBeside provides true,
        ) {
            BoxWithConstraints(Modifier.fillMaxSize().background(background)) {
                val reduceBlur by AppSettings.reduceDynamicBlur.collectAsState()
                val active = liquidGlass && isGlassSupported()
                val glass = PhoneGlass(
                    haze = remember { HazeState() },
                    appBackdrop = appBackdrop,
                    pageBackdrop = rememberSnapshotBackdrop(),
                    barScroll = rememberFloatingTabBarScrollConnection(),
                    active = active,
                    samples = active && !reduceBlur,
                )
                val density = LocalDensity.current
                shell.player.windowHeight = with(density) { maxHeight.toPx() }
                shell.player.flingVelocity = with(density) { PLAYER_PULL_FLING_VELOCITY.toPx() }

                val wide = maxWidth >= WIDE_WINDOW
                shell.wide = wide
                val caption = captionHeight()
                // The long top bar is the title bar as well, so nothing keeps clear of a second one.
                CompositionLocalProvider(LocalCaptionHeight provides if (wide) 0.dp else caption) {
                    Isolated { PhoneBody(shell, app, glass, maxWidth, hasCaption = caption > 0.dp) }
                }
                val away by DesktopWindowVisibility.away.collectAsState()
                CompositionLocalProvider(LocalArtworkMotion provides !away) {
                    Isolated { PhonePlayerLayer(shell, app, glass, maxWidth, maxHeight) }
                }
                Isolated { PhoneMenus(shell, app, glass) }
                Isolated { PhonePrompts(shell, app, glass) }
                app.Dialogs(shell, glass.haze)
                WindowCaption(
                    ink = if (shell.playerOpen) Color.White else MaterialTheme.colorScheme.onBackground,
                    buttonsOnly = wide && !shell.playerOpen,
                )
            }
        }
    }
}

/** The pages and the bars over them, which nobody draws while the player covers them. */
@Composable
private fun PhoneBody(shell: PhoneShell, app: PhoneApp, glass: PhoneGlass, windowWidth: Dp, hasCaption: Boolean) {
    val away by DesktopWindowVisibility.away.collectAsState()
    val covered = shell.playerOpen && shell.dock.attached && shell.dock.openFraction() >= 1f
    Box(
        Modifier
            .fillMaxSize()
            .drawWithContent { if (!covered) drawContent() },
    ) {
        PhonePageHost(shell, app, glass, windowWidth, artworkMotion = !shell.playerOpen && !away)
        if (shell.wide) {
            WideBars(shell, app, glass, hasCaption)
        } else {
            PhoneTopEdge(shell, glass)
            PhoneTopBar(shell, app, glass)
            PhoneBottomBars(shell, app, glass)
        }
        PhoneTopMenus(shell, app, glass)
    }
}

@Composable
private fun PhonePageHost(
    shell: PhoneShell,
    app: PhoneApp,
    glass: PhoneGlass,
    windowWidth: Dp,
    artworkMotion: Boolean,
) {
    val navigator = shell.navigator
    val stack = shell.pages.stack
    val visibleEntry = navigator.visibleEntry()
    val detail = stack.lastOrNull()

    // The search over a list belongs to the page it was opened on.
    LaunchedEffect(detail?.browseId) { shell.detailSearching = false }

    // A page gone from the stack takes its scroll and its saved state with it.
    val pageStates = rememberSaveableStateHolder()
    val seen = remember { mutableSetOf<String>() }
    val live = navigator.entries.map { AppDestination.Route(it).key } +
        stack.map { AppDestination.Release(it.browseId).key }
    LaunchedEffect(live) {
        val gone = seen.filter { it !in live }
        delay(PAGE_KEEP_MS)
        gone.forEach(pageStates::removeState)
        seen.removeAll(gone.toSet())
        val open = stack.mapTo(HashSet()) { it.browseId }
        shell.detailLists.keys.retainAll(open)
        shell.folders.keys.retainAll(open)
    }

    val padding = PaddingValues(
        top = topBarContentPadding(),
        bottom = when {
            shell.wide -> wideBottomPadding(playing = app.song != null)
            app.song != null -> 210.dp
            else -> 140.dp
        },
    )
    val reduceMotion by AppSettings.reduceAnimation.collectAsState()
    val travel = with(LocalDensity.current) { PAGE_TRAVEL.roundToPx() }
    val destination = when {
        visibleEntry != null -> AppDestination.Route(visibleEntry)
        detail != null -> AppDestination.Release(detail.browseId)
        else -> AppDestination.Tab(shell.tab)
    }
    // How many pages were open over the tab when each page was last the one showing.
    val depth = navigator.entries.size + stack.size
    val depths = remember { HashMap<String, Int>() }
    depths[destination.key] = depth
    Box(
        Modifier
            .fillMaxSize()
            .snapshotBackdropSource(glass.pageBackdrop, floor = MaterialTheme.colorScheme.background),
    ) {
        AnimatedContent(
            targetState = destination,
            contentKey = { it.key },
            transitionSpec = {
                pageMove(initialState, targetState, depths[initialState.key] ?: 0, depth, reduceMotion).transform(travel)
            },
            modifier = Modifier
                .hazeSource(glass.haze)
                .then(if (glass.samples) Modifier.layerBackdrop(glass.appBackdrop) else Modifier)
                .then(if (glass.active) Modifier.nestedScroll(glass.barScroll) else Modifier),
            label = "content",
        ) { destination ->
            val key = destination.key
            val page = (destination as? AppDestination.Release)
                ?.let { release -> stack.lastOrNull()?.takeIf { it.browseId == release.browseId } }
            // Kept through the page's fade out, which outlives its place in the stack.
            val held = remember(key) { mutableStateOf(page) }
            if (page != null) held.value = page
            val motion = artworkMotion && transition.targetState == EnterExitState.Visible
            CompositionLocalProvider(LocalPlayingBarsMotion provides motion, LocalArtworkMotion provides motion) {
                when (destination) {
                    is AppDestination.Tab -> PhoneTab(shell, app, destination.index, padding, artworkMotion)
                    is AppDestination.Route -> {
                        seen += key
                        pageStates.SaveableStateProvider(key) {
                            PhoneRoute(shell, app, destination.entry.route, padding, windowWidth)
                        }
                    }
                    is AppDestination.Release -> {
                        seen += key
                        pageStates.SaveableStateProvider(key) {
                            held.value?.let { PhoneDetail(shell, app, it, padding) }
                        }
                    }
                }
            }
        }
    }
}

/** The list the page showing scrolls, for the bar over it. */
internal fun PhoneShell.currentList(): LazyListState = when {
    app.mood != null && tab == TAB_EXPLORE -> moodList
    tab == TAB_HOME -> homeList
    tab == TAB_EXPLORE -> exploreList
    tab == TAB_RADIO -> mixesList
    tab == TAB_LIBRARY -> libraryList
    else -> searchList
}

/** [content] in a recompose scope of its own, so state read in it recomposes it alone. */
@Composable
internal fun Isolated(content: @Composable () -> Unit) = content()

/** How long a page's state outlives it: longer than any transition away from it. */
private const val PAGE_KEEP_MS = 500L
private val PAGE_TRAVEL = 36.dp
private val PLAYER_PULL_FLING_VELOCITY = 400.dp
