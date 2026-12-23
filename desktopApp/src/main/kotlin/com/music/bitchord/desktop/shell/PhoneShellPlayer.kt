package com.music.bitchord.desktop.shell

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.music.bitchord.R
import com.music.bitchord.data.YtMusicRepository
import com.music.bitchord.data.model.BrowseType
import com.music.bitchord.data.model.PlaybackSourceType
import com.music.bitchord.data.model.Song
import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.desktop.DesktopExternalLinks
import com.music.bitchord.desktop.DesktopListenTogether
import androidx.compose.ui.res.stringResource
import com.music.bitchord.ui.components.HeldContextMenu
import com.music.bitchord.ui.components.IosMenuPopover
import com.music.bitchord.ui.components.LongPressOrigin
import com.music.bitchord.ui.components.MenuAnchor
import com.music.bitchord.ui.components.QueueActionNotice
import com.music.bitchord.ui.components.QueueActionNoticeHost
import com.music.bitchord.ui.components.backdrop.backdrops.layerBackdrop
import com.music.bitchord.ui.components.backdrop.backdrops.rememberLayerBackdrop
import com.music.bitchord.ui.components.backdrop.backdrops.rememberSnapshotBackdrop
import com.music.bitchord.ui.components.backdrop.backdrops.snapshotBackdropSource
import com.music.bitchord.ui.navigation.AppRoute
import com.music.bitchord.ui.player.LocalPlayerDock
import com.music.bitchord.ui.player.NowPlayingScreen
import com.music.bitchord.ui.player.QueueAutoMixPill
import com.music.bitchord.ui.player.QueueBulkAction
import com.music.bitchord.ui.player.QueueSongPreview
import dev.chrisbanes.haze.HazeState
import dev.chrisbanes.haze.hazeSource
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The phone's player sheet as a layer of the window, on the same spring and the same pull. */
@Composable
internal fun PhonePlayerLayer(shell: PhoneShell, app: PhoneApp, glass: PhoneGlass, windowWidth: Dp, windowHeight: Dp) {
    val song = app.song
    if (!shell.playerOpen || song == null) return
    val dock = shell.dock
    val motion = shell.player
    val reduceBlur by AppSettings.reduceDynamicBlur.collectAsState()
    DisposableEffect(dock) {
        dock.sheetOffset = { motion.offset }
        onDispose { dock.sheetOffset = null }
    }
    // The dim over the page, which goes as the player covers it.
    Box(
        Modifier
            .fillMaxSize()
            .drawBehind {
                val open = dock.openFraction()
                if (open > 0f && open < 1f) drawRect(Color.Black.copy(alpha = PLAYER_SCRIM_ALPHA * open))
            },
    )
    val haze = remember { HazeState() }
    val still = rememberSnapshotBackdrop()
    val live = rememberLayerBackdrop()
    var liveCanvas by remember { mutableStateOf(false) }
    val menuUp = shell.songActions != null && shell.songMenuOrigin == null && shell.menuFromPlayer
    LaunchedEffect(menuUp, reduceBlur) {
        if (!menuUp || reduceBlur) {
            delay(SNAPSHOT_RELEASE_DELAY_MS)
            still.release()
        }
    }
    val drag = rememberDraggableState { motion.drag(it) }
    Box(
        Modifier
            .offset { IntOffset(0, motion.offset.roundToInt()) }
            .fillMaxSize()
            .onSizeChanged {
                dock.sheetTravel = it.height.toFloat()
                motion.laidOut = true
            }
            .clip(PlayerSheetShape)
            // Presses the player has no use for stop here rather than reaching the page under it.
            .clickable(interactionSource = null, indication = null, onClick = {})
            .draggable(drag, Orientation.Vertical, onDragStopped = { motion.release(it) }),
    ) {
        Box(
            Modifier
                .fillMaxSize()
                .then(
                    when {
                        reduceBlur -> Modifier
                        liveCanvas -> Modifier.layerBackdrop(live)
                        else -> Modifier.snapshotBackdropSource(still)
                    },
                )
                .then(if (reduceBlur) Modifier else Modifier.hazeSource(haze)),
        ) {
            CompositionLocalProvider(LocalPlayerDock provides dock) {
                PlayerContent(shell, app, song, windowWidth, windowHeight, onLiveCanvas = { liveCanvas = it }) {
                    if (!reduceBlur && !liveCanvas) still.capture()
                }
            }
        }
        // The grabber takes a click as well as a drag: a mouse has no flick to throw it down with.
        Box(
            Modifier
                .align(Alignment.TopCenter)
                .offset(y = captionHeight())
                .fillMaxWidth(0.2f)
                .height(24.dp)
                .clickable(interactionSource = null, indication = null, onClick = shell::closePlayer),
        )
        IosMenuPopover(
            item = shell.songActions?.takeIf { shell.songMenuOrigin == null && shell.menuFromPlayer },
            anchor = shell.songMenuAnchor,
            onDismiss = { shell.songActions = null },
            backdrop = if (liveCanvas) live else still,
        ) { SongMenuBody(shell, app, it) }
        HeldContextMenu(
            item = shell.songActions?.takeIf { shell.menuFromPlayer },
            held = shell.songMenuOrigin,
            hazeState = haze,
            inPlayerSheet = true,
            preview = if (shell.menuFromQueue) ({ QueueSongPreview(it) }) else null,
            onDismiss = { shell.songActions = null },
            onPreviewClick = shell::previewClicked,
        ) { SongMenuBody(shell, app, it) }
    }
}

@Composable
private fun PlayerContent(
    shell: PhoneShell,
    app: PhoneApp,
    playing: Song,
    windowWidth: Dp,
    windowHeight: Dp,
    onLiveCanvas: (Boolean) -> Unit,
    captureForMenu: () -> Unit,
) {
    // What started this track knew its title and cover, seldom its album or every credited artist.
    var links by remember { mutableStateOf<Song?>(null) }
    LaunchedEffect(playing.videoId) {
        links = null
        if (playing.localUri != null) return@LaunchedEffect
        if (playing.albumId != null && playing.artistId != null && playing.artists.isNotEmpty()) return@LaunchedEffect
        links = YtMusicRepository.trackLinks(playing.videoId).getOrNull()
    }
    val song = links?.takeIf { it.videoId == playing.videoId }?.let(playing::withLinks) ?: playing
    val party by DesktopListenTogether.state.collectAsState()
    val blocked: () -> Unit = { shell.refusedByHost() }
    val queueLabel = stringResource(R.string.queue)

    fun openMenu(target: Song, fromQueue: Boolean) {
        shell.menuFromPlayer = true
        shell.menuFromQueue = fromQueue
        shell.songMenuOrigin = if (fromQueue) LongPressOrigin.consume() else null
        shell.songMenuAnchor = MenuAnchor.consume()
        shell.songActions = target
        captureForMenu()
    }

    NowPlayingScreen(
        song = song,
        playedBy = party.playback?.let { it.startedByName?.takeIf(String::isNotBlank) }?.takeIf { party.inParty },
        accountName = app.account?.name,
        windowWidth = windowWidth,
        windowHeight = windowHeight,
        menuOpen = { shell.songActions != null && shell.menuFromPlayer && shell.songMenuOrigin == null },
        onLiveCanvasChanged = onLiveCanvas,
        isPlaying = app.isPlaying,
        isLoading = app.isLoading,
        position = app.position,
        durationMs = app.durationMs,
        audioVersionSwitching = false,
        qualityUpgraded = false,
        onPlayPause = app::togglePlayPause,
        onNext = app::next,
        onPrevious = app::previous,
        previousRestarts = app::previousRestarts,
        currentPlaybackSong = { app.song },
        onBlockedControl = blocked,
        onSeekFraction = { fraction -> if (app.durationMs > 0) shell.seek((fraction * app.durationMs).toLong()) },
        onSeek = shell::seek,
        queue = app.queue,
        queueIndex = app.queueIndex,
        hasPrevious = app.hasPrevious,
        hasNext = app.hasNext,
        repeatMode = app.repeatMode,
        shuffleEnabled = app.shuffle,
        autoplayEnabled = app.autoplay,
        signedIn = app.signedIn,
        likeStatus = app.likeStatus(playing),
        onToggleLike = { app.toggleLike(playing) },
        onToggleShuffle = { if (!shell.refusedByHost()) app.setShuffle(!app.shuffle) },
        onCycleRepeat = app::cycleRepeat,
        onToggleAutoplay = { if (!shell.refusedByHost()) app.toggleAutoplay() },
        queueAutoMixControl = { modifier ->
            QueueAutoMixPill(checked = app.automix, enabled = !app.inParty, onToggle = app::toggleAutomix, modifier = modifier)
        },
        onJumpTo = app::jumpTo,
        onRemoveFromQueue = { shell.removeFromQueue(listOf(it)) },
        onQueueSwipeToQueue = { index, queued ->
            app.removeFromQueue(index)
            app.queueLast(listOf(queued))
            true
        },
        onQueueBulkAction = { songs, action ->
            when (action) {
                QueueBulkAction.PLAYLIST -> shell.askForPlaylist(songs)
                QueueBulkAction.DOWNLOAD -> {
                    shell.download(songs.filter { it.localUri == null }.distinctBy { it.videoId }, null)
                    true
                }
            }
        },
        onQueueRemoveEntries = { entries ->
            val seen = HashMap<Pair<String, String?>, Int>()
            val at = app.queue.mapIndexedNotNull { index, queued ->
                val key = queued.videoId to queued.queueEntryId
                val occurrence = seen.merge(key, 1, Int::plus)!! - 1
                index.takeIf {
                    entries.any { it.mediaId == key.first && it.queueEntryId == key.second && it.occurrence == occurrence }
                }
            }
            shell.removeFromQueue(at)
        },
        onQueueAddAllToPlaylist = { shell.addToPlaylist(it, null) },
        queueUndoNotice = { queueHaze ->
            QueueActionNoticeHost(
                notice = shell.queueNotice,
                hazeState = queueHaze,
                actionLabel = stringResource(R.string.queue_undo_action),
                onAction = shell::undoQueueEdit,
            )
        },
        onMoveInQueue = app::moveInQueue,
        onQueueSongMenu = { _, queued -> openMenu(queued, fromQueue = true) },
        onOpenMenu = { openMenu(song, fromQueue = false) },
        onClearQueue = app::clearQueue,
        onOpenAlbum = { id ->
            shell.closePlayer()
            shell.pages.openDetail(id, song.albumName ?: song.title, song.artist, song.thumbnailUrl, BrowseType.ALBUM)
        },
        onOpenArtist = { id, name ->
            shell.closePlayer()
            shell.openArtist(id, name)
        },
        onOpenPlaybackSource = { shell.openPlaybackSource(song, queueLabel) },
        onListenTogether = {
            shell.closePlayer()
            shell.navigator.pushAll(AppRoute.Settings, AppRoute.ListenTogether)
        },
        lyrics = app.lyrics,
        lyricsSource = app.lyricsSource,
        lyricsProviderStates = app.lyricsProviders,
        onSelectLyricsProvider = app::selectLyricsProvider,
        lyricsUnavailable = app.lyricsUnavailable,
        lyricsOffsetOpen = shell.lyricsOffsetOpen,
        onDismissLyricsOffset = { shell.lyricsOffsetOpen = false },
        modifier = Modifier.fillMaxSize().background(Color.Black),
    )
}

/** Stops a second short, so dragging to the end shows the end rather than the next track. */
internal fun PhoneShell.seek(target: Long) {
    if (refusedByHost()) return
    val duration = app.durationMs
    app.seek(
        if (duration > 0) target.coerceIn(0L, (duration - SEEK_END_GUARD_MS).coerceAtLeast(0L)) else target.coerceAtLeast(0L),
    )
}

/** Back to whatever the playing track was started from. */
private fun PhoneShell.openPlaybackSource(song: Song, queueLabel: String) {
    val id = song.playbackSourceId
    closePlayer()
    navigator.clear()
    when (song.playbackSourceType ?: PlaybackSourceType.QUEUE) {
        PlaybackSourceType.BROWSE -> id?.let {
            app.openMood(null)
            pages.openDetail(it, song.playbackSource ?: song.albumName ?: queueLabel)
        }
        PlaybackSourceType.HOME -> showTab(TAB_HOME)
        PlaybackSourceType.SEARCH -> showTab(TAB_SEARCH)
        PlaybackSourceType.EXPLORE -> tab = TAB_EXPLORE
        PlaybackSourceType.HISTORY -> navigator.push(AppRoute.History)
        PlaybackSourceType.REPLAY -> {
            replayLanding = com.music.bitchord.ui.replay.ReplayStoryPage.INTRO
            navigator.push(AppRoute.Replay)
        }
        PlaybackSourceType.SHARED_LINK -> id?.let { DesktopExternalLinks.open("https://music.youtube.com/watch?v=$it") }
        PlaybackSourceType.QUEUE -> Unit
    }
}

private fun PhoneShell.showTab(index: Int) {
    app.openMood(null)
    tab = index
}

private const val PLAYER_SCRIM_ALPHA = 0.32f
private const val SEEK_END_GUARD_MS = 1_000L

/**
 * A rectangle reaching a sheet's height above the sheet: on its way down to the mini player the
 * cover travels ahead of the sheet carrying it, and a plain rectangle would cut it off mid-air.
 */
private object PlayerSheetShape : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline =
        Outline.Rectangle(Rect(0f, -size.height, size.width, size.height))
}
