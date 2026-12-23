package com.music.bitchord.desktop.shell

import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import com.music.bitchord.R
import com.music.bitchord.data.model.HomeSectionPref
import com.music.bitchord.data.LocalGroups
import com.music.bitchord.data.YtMusicRepository
import com.music.bitchord.data.model.BrowseType
import com.music.bitchord.data.model.HomeLayout
import com.music.bitchord.data.model.LikeStatus
import com.music.bitchord.data.model.Song
import com.music.bitchord.data.model.UiState
import com.music.bitchord.data.model.UserPlaylist
import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.desktop.DesktopExternalLinks
import com.music.bitchord.desktop.DesktopQueueSource
import com.music.bitchord.data.model.PlaybackSourceType
import com.music.bitchord.download.DownloadTarget
import com.music.bitchord.download.Downloads
import androidx.compose.ui.res.stringResource
import com.music.bitchord.ui.components.ArtistPickerDialog
import com.music.bitchord.ui.components.BrowseActionsMenu
import com.music.bitchord.ui.components.BrowseTarget
import com.music.bitchord.ui.components.HeldContextMenu
import com.music.bitchord.ui.components.HomeLayoutDialog
import com.music.bitchord.ui.components.IosMenuPopover
import com.music.bitchord.ui.components.PlaylistPickerSheet
import com.music.bitchord.ui.components.SongActionsMenu
import com.music.bitchord.ui.components.SpotifyImportAlert
import com.music.bitchord.ui.components.isGlassSupported
import com.music.bitchord.data.model.openableArtists
import com.music.bitchord.ui.player.QueueSongPreview
import com.music.bitchord.ui.replay.ReplayStories
import com.music.bitchord.ui.screens.isSpeedDialSource
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What a page's own menus are drawn over is held still while one is up, as on the phone. */
internal const val SNAPSHOT_RELEASE_DELAY_MS = 400L

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PhoneMenus(shell: PhoneShell, app: PhoneApp, glass: PhoneGlass) {
    val reduceBlur by AppSettings.reduceDynamicBlur.collectAsState()
    val inPlayer = shell.menuFromPlayer && shell.playerOpen
    val pageMenuUp = (shell.songActions != null && shell.songMenuOrigin == null && !inPlayer) ||
        (shell.browseActions != null && shell.browseMenuOrigin == null && !shell.browseRenaming)
    LaunchedEffect(pageMenuUp, reduceBlur) {
        if (pageMenuUp && !reduceBlur && isGlassSupported()) {
            glass.pageBackdrop.capture()
        } else {
            delay(SNAPSHOT_RELEASE_DELAY_MS)
            glass.pageBackdrop.release()
        }
    }
    val closeSong = { shell.songActions = null }
    val closeBrowse = { shell.browseActions = null }

    HeldContextMenu(
        item = shell.songActions?.takeUnless { inPlayer },
        held = shell.songMenuOrigin,
        hazeState = glass.haze,
        onDismiss = closeSong,
        onPreviewClick = { shell.openAlbumOf(it) },
    ) { SongMenuBody(shell, app, it) }
    IosMenuPopover(
        item = shell.songActions?.takeIf { shell.songMenuOrigin == null && !inPlayer },
        anchor = shell.songMenuAnchor,
        onDismiss = closeSong,
        backdrop = glass.pageBackdrop,
        hazeState = glass.haze,
    ) { SongMenuBody(shell, app, it) }
    LaunchedEffect(shell.playerOpen) {
        if (!shell.playerOpen && shell.menuFromPlayer) shell.songActions = null
    }
    LaunchedEffect(shell.songActions == null) {
        if (shell.songActions == null) {
            shell.songMenuOrigin = null
            shell.songMenuAnchor = null
            shell.menuFromQueue = false
            shell.menuFromHistory = false
        }
    }

    shell.browseActions?.takeIf { shell.browseRenaming }?.let { target ->
        ModalBottomSheet(onDismissRequest = closeBrowse, containerColor = MaterialTheme.colorScheme.background) {
            BrowseMenuBody(shell, app, target)
        }
    }
    HeldContextMenu(
        item = shell.browseActions,
        held = shell.browseMenuOrigin,
        hazeState = glass.haze,
        onDismiss = closeBrowse,
        onPreviewClick = { target ->
            closeBrowse()
            target.browseId?.let {
                shell.pages.openDetail(it, target.title, target.subtitle, target.thumbnailUrl, target.type)
            }
        },
    ) { BrowseMenuBody(shell, app, it) }
    IosMenuPopover(
        item = shell.browseActions?.takeIf { shell.browseMenuOrigin == null && !shell.browseRenaming },
        anchor = shell.browseMenuAnchor,
        onDismiss = closeBrowse,
        backdrop = glass.pageBackdrop,
        hazeState = glass.haze,
    ) { BrowseMenuBody(shell, app, it) }
    LaunchedEffect(shell.browseActions == null) {
        if (shell.browseActions == null) {
            shell.browseMenuOrigin = null
            shell.browseMenuAnchor = null
            shell.browseRenaming = false
        }
    }
}

/** A track's menu, on a page or over the player. */
@Composable
internal fun SongMenuBody(shell: PhoneShell, app: PhoneApp, held: Song) {
    val fromPlayer = shell.menuFromPlayer
    val fromQueue = shell.menuFromQueue
    val close = { shell.songActions = null }
    // A row off a feed card knows neither its album nor its artist's page; the menu asks.
    val needsLinks = held.localUri == null && held.videoId.isNotBlank() && (held.albumId == null || held.artistId == null)
    var links by remember(held.videoId) { mutableStateOf<Song?>(null) }
    var linksLoading by remember(held.videoId) { mutableStateOf(needsLinks) }
    LaunchedEffect(held.videoId, needsLinks) {
        if (!needsLinks) return@LaunchedEffect
        linksLoading = true
        links = YtMusicRepository.trackLinks(held.videoId).getOrNull()
        linksLoading = false
    }
    val song = links?.takeIf { needsLinks && it.videoId == held.videoId }?.let(held::withLinks) ?: held
    val detail = shell.pages.stack.lastOrNull()?.takeIf { !fromPlayer && shell.navigator.visibleEntry() == null }
    val automix = app.automix
    val playlist = shell.pages.editablePlaylist(detail?.browseId)?.takeIf { song.setVideoId != null }
    val local = app.localPlaylists.firstOrNull { it.browseId == detail?.browseId }
    val playing = fromPlayer && app.song?.videoId == song.videoId

    SongActionsMenu(
        song = song,
        fromQueue = fromQueue,
        signedIn = app.signedIn,
        likeStatus = app.likeStatus(song),
        onPlayNext = { close(); shell.queueNext(listOf(song)) },
        onAddToQueue = { close(); shell.queueLast(listOf(song)) },
        onStartRadio = {
            close()
            if (!shell.refusedByHost()) {
                app.startRadio(song)
                shell.notify(text(R.string.radio_started, song.title))
            }
        },
        onDownload = { shell.download(listOf(song), null) },
        onToggleLike = { app.toggleLike(song) },
        onToggleDislike = {
            val was = app.likeStatus(song)
            app.toggleDislike(song)
            // Disliking what is playing skips it, once.
            if (was != LikeStatus.DISLIKE && app.song?.videoId == song.videoId) app.next()
        },
        onAddToPlaylist = { close(); shell.addToPlaylist(listOf(song), null) },
        onRemoveFromPlaylist = when {
            playlist != null -> ({ close(); shell.pages.removeFromPlaylist(playlist.browseId, song) })
            local != null -> ({ close(); shell.pages.removeFromLocalPlaylist(local.browseId, song) })
            else -> null
        },
        onRemoveFromHistory = song.feedbackToken?.takeIf { shell.menuFromHistory }?.let { token ->
            {
                close()
                shell.scope.launch {
                    if (!shell.pages.removeFromHistory(token)) shell.notify(text(R.string.remove_from_history_failed))
                }
            }
        },
        onOpenAlbum = { id ->
            close()
            shell.closePlayer()
            shell.pages.openDetail(id, song.albumName ?: song.title, song.artist, song.thumbnailUrl, BrowseType.ALBUM)
        },
        onOpenArtist = { credited ->
            close()
            if (credited.size > 1) {
                shell.artistPicker = song
            } else {
                credited.firstOrNull()?.let { artist ->
                    shell.closePlayer()
                    shell.openArtist(artist.browseId, artist.name)
                }
            }
        },
        resolvingLinks = needsLinks && linksLoading,
        showSleepTimer = fromPlayer && !fromQueue,
        onRollbackToOriginal = if (playing && app.canRevertToOriginal) ({ close(); app.revertToOriginal() }) else null,
        onUpgradeQuality = if (playing && app.canUpgradeQuality) ({ close(); app.upgradeQuality() }) else null,
        onShare = if (song.videoId.isBlank() || song.localUri != null) {
            null
        } else {
            { close(); shell.share("https://music.youtube.com/watch?v=${song.videoId}") }
        },
        onCopyLog = if (fromPlayer && !fromQueue) ({ close(); app.settings.copyLog() }) else null,
        onLyricsOffset = if (fromPlayer && !fromQueue) ({ close(); shell.lyricsOffsetOpen = true }) else null,
        onAutomixOverview = if (fromPlayer && !fromQueue && automix) {
            { close(); com.music.bitchord.ui.player.MixViewRequest.open = true }
        } else {
            null
        },
    )
}

internal fun Song.withLinks(extra: Song): Song = copy(
    artistId = artistId ?: extra.artistId,
    artists = if (artists.size >= extra.artists.size) artists else extra.artists,
    artist = artist.ifBlank { extra.artist },
    albumId = albumId ?: extra.albumId,
    albumName = albumName ?: extra.albumName,
)

private fun PhoneShell.openAlbumOf(song: Song) {
    val id = song.albumId ?: return
    songActions = null
    closePlayer()
    pages.openDetail(id, song.albumName ?: song.title, song.artist, song.thumbnailUrl, BrowseType.ALBUM)
}

internal fun PhoneShell.previewClicked(song: Song) = openAlbumOf(song)

/** An album's or playlist's menu, from its card or its page. */
@Composable
private fun BrowseMenuBody(shell: PhoneShell, app: PhoneApp, target: BrowseTarget) {
    val pages = shell.pages
    val close = { shell.browseActions = null }
    fun act(action: (List<Song>) -> Unit): () -> Unit = {
        close()
        shell.withSongs(target, action)
    }
    LaunchedEffect(target.browseId) { pages.resolvePlaylistOwnership(target.browseId) }
    val id = target.browseId
    val remote = id != null && !id.startsWith("local:")
    val playlist = pages.editablePlaylist(id)
    val local = app.localPlaylists.firstOrNull { it.browseId == id }
    val pinned by AppSettings.pinnedPlaylists.collectAsState()
    val pinnable = id?.takeIf { target.type == BrowseType.PLAYLIST && !it.startsWith(LocalGroups.PREFIX) }
    fun play(songs: List<Song>, shuffled: Boolean) {
        if (shell.refusedByHost()) return
        app.playSongs(
            songs,
            if (shuffled) songs.indices.random() else 0,
            DesktopQueueSource(target.title, PlaybackSourceType.BROWSE, id),
            shuffled,
        )
    }

    BrowseActionsMenu(
        target = target.copy(
            playlist = playlist ?: local?.let {
                UserPlaylist(playlistId = it.id, title = it.title, subtitle = "", thumbnailUrl = null)
            },
        ),
        onRenameInSheet = {
            shell.browseRenaming = true
            shell.browseMenuOrigin = null
        },
        startRenaming = shell.browseRenaming,
        onPlayNext = act(shell::queueNext),
        onAddToQueue = act(shell::queueLast),
        onPlay = act { play(it, shuffled = false) }.takeIf { target.fromCard },
        onShuffle = act { play(it, shuffled = true) }.takeIf { target.fromCard },
        onAddToPlaylists = if (target.type == BrowseType.ALBUM && id != null) {
            act { shell.addToPlaylist(it, target.title) }
        } else {
            null
        },
        onOpen = id?.takeIf { target.fromCard }?.let {
            {
                close()
                pages.openDetail(it, target.title, target.subtitle, target.thumbnailUrl, target.type)
            }
        },
        onDownloadAll = if (remote || local != null) {
            act { songs ->
                shell.download(
                    songs,
                    id?.takeIf { target.type != BrowseType.ARTIST }?.let {
                        DownloadTarget(
                            id = it,
                            title = target.title,
                            subtitle = target.subtitle,
                            thumbnailUrl = target.thumbnailUrl,
                            playlist = target.type == BrowseType.PLAYLIST,
                        )
                    },
                )
            }
        } else {
            null
        },
        onShare = id?.takeIf { remote && (target.type == BrowseType.ALBUM || target.type == BrowseType.PLAYLIST) }?.let {
            {
                close()
                shell.share(
                    if (target.type == BrowseType.PLAYLIST) {
                        "https://music.youtube.com/playlist?list=${it.removePrefix("VL")}"
                    } else {
                        "https://music.youtube.com/browse/$it"
                    },
                )
            }
        },
        isPinned = pinnable != null && pinnable in pinned,
        onTogglePin = pinnable?.let {
            {
                val nowPinned = AppSettings.togglePinnedPlaylist(it)
                if (!nowPinned && it !in pinned) {
                    shell.notify(text(R.string.pinned_playlist_limit, AppSettings.MAX_PINNED_PLAYLISTS))
                }
                close()
            }
        },
        onRename = when {
            playlist != null -> { name -> close(); pages.renamePlaylist(playlist, name) }
            local != null -> { name -> close(); pages.renameLocalPlaylist(local.browseId, name) }
            else -> null
        },
        onReorder = playlist?.let { { close(); shell.startReorder(it) } },
        onDelete = when {
            playlist != null -> ({ close(); pages.deletePlaylist(playlist) })
            local != null -> ({ close(); pages.deleteLocalPlaylist(local.browseId) })
            else -> null
        },
        onDeleteDownload = target.downloadId?.let {
            {
                close()
                shell.scope.launch { Downloads.deleteCollection(it) }
            }
        },
    )
}

// ── What is asked over everything ──

@Composable
internal fun PhonePrompts(shell: PhoneShell, app: PhoneApp, glass: PhoneGlass) {
    shell.replayStory?.let { start ->
        shell.replaySummary?.takeUnless { it.isEmpty }?.let { summary ->
            ReplayStories(
                summary = summary,
                start = start,
                onClose = { shell.replayStory = null },
                onShare = { page -> shell.saveReplayCard(summary, page) },
            )
        }
    }
    shell.artistPicker?.let { song ->
        ArtistPickerDialog(
            song = song,
            artists = song.openableArtists(),
            onDismiss = { shell.artistPicker = null },
            onPick = { artist ->
                shell.artistPicker = null
                shell.closePlayer()
                shell.openArtist(artist.browseId, artist.name)
            },
        )
    }
    val songs = shell.playlistSongs
    if (songs != null || shell.creatingPlaylist) PlaylistPrompt(shell, app, songs.orEmpty())
    if (shell.spotifyImportOpen) {
        SpotifyImportAlert(
            hazeState = glass.haze,
            signedIn = app.signedIn,
            onImported = { title, privacy, found ->
                shell.scope.launch {
                    val id = app.importSpotifyPlaylist(title, privacy, found)
                    shell.notify(text(R.string.spotify_import_done, title))
                    id?.let {
                        shell.pages.openDetail(
                            it,
                            title,
                            plural(R.plurals.song_count_plural, found.size),
                            found.firstOrNull()?.thumbnailUrl,
                        )
                    }
                }
            },
            onDismiss = { shell.spotifyImportOpen = false },
        )
    }
    if (shell.homeLayoutOpen) {
        HomeLayoutDialog(
            sections = homeSections(app.home),
            hazeState = glass.haze,
            onDismiss = { shell.homeLayoutOpen = false },
        )
    }
    PhoneSettingsPrompts(shell, app, glass.haze)
}

/** The playlists to add to, or a name for a new one: the account's, or this computer's signed out. */
@Composable
private fun PlaylistPrompt(shell: PhoneShell, app: PhoneApp, songs: List<Song>) {
    val pages = shell.pages
    // A file on this computer means nothing to YouTube, so it can only join a playlist kept here.
    val offline = !app.signedIn || songs.any { it.localUri != null && !it.videoId.isYouTubeId() }
    LaunchedEffect(offline) { if (!offline) pages.loadPlaylists() }
    val choices = if (offline) {
        app.localPlaylists.map { playlist ->
            UserPlaylist(
                playlistId = playlist.id,
                title = playlist.title,
                subtitle = plural(R.plurals.song_count_plural, playlist.songs.size),
                thumbnailUrl = playlist.songs.firstNotNullOfOrNull { it.thumbnailUrl },
            )
        }
    } else {
        pages.playlists
    }
    fun report(result: PhonePages.Added) = shell.notify(
        when {
            result.added > 1 && songs.size == 1 -> plural(R.plurals.added_to_playlists_notice, result.added)
            result.added > 0 -> text(R.string.song_added_to_playlist)
            result.alreadyThere > 0 && result.failed == 0 -> text(R.string.song_already_in_playlist)
            else -> text(R.string.failed)
        },
    )
    PlaylistPickerSheet(
        playlists = choices,
        loading = !offline && pages.playlistsLoading,
        song = songs.firstOrNull(),
        startCreating = songs.isEmpty(),
        offline = offline,
        headerTitle = shell.playlistHeader,
        onDismiss = {
            shell.playlistSongs = null
            shell.creatingPlaylist = false
            shell.finishPlaylistPrompt(false)
        },
        onAdd = { picked ->
            if (offline) {
                val ids = picked.mapTo(HashSet()) { LOCAL_PLAYLIST_PAGE + it.playlistId }
                report(pages.addToLocalPlaylists(ids, songs))
            } else {
                shell.scope.launch { report(pages.addToPlaylists(picked, songs)) }
            }
            shell.finishPlaylistPrompt(true)
        },
        onCreate = { title, privacy ->
            if (offline) {
                pages.createLocalPlaylist(title, songs)
                if (songs.isNotEmpty()) shell.notify(text(R.string.song_added_to_playlist))
            } else {
                shell.scope.launch {
                    val made = pages.createAccountPlaylist(title, privacy, songs)
                    if (made == null) shell.notify(text(R.string.failed))
                    else if (songs.isNotEmpty()) shell.notify(text(R.string.song_added_to_playlist))
                }
            }
            shell.finishPlaylistPrompt(true)
        },
    )
}

private fun String.isYouTubeId() = length == 11 && none { it == ':' || it == '/' || it == '.' }

@Composable
private fun homeSections(state: UiState<List<com.music.bitchord.data.model.HomeShelf>>): List<HomeSectionPref> {
    val topPicksHidden by AppSettings.hideTopPicks.collectAsState()
    val moodsHidden by AppSettings.hideHomeMoods.collectAsState()
    val speedDial by AppSettings.homeSpeedDial.collectAsState()
    val topPicksTitle = stringResource(R.string.home_section_top_picks)
    val moodsTitle = stringResource(R.string.find_your_mood)
    val recentsTitle = stringResource(R.string.shelf_recents)
    val speedDialTitle = stringResource(R.string.speed_dial)
    val moods = HomeSectionPref(HomeLayout.FIND_YOUR_MOOD, moodsTitle)
    return buildList {
        if (!topPicksHidden) add(HomeSectionPref(HomeLayout.TOP_PICKS, topPicksTitle))
        val shelves = (state as? UiState.Success)?.data.orEmpty()
        val dial = if (speedDial) shelves.firstOrNull { isSpeedDialSource(it.title) && it.items.isNotEmpty() } else null
        shelves.forEachIndexed { index, shelf ->
            val key = HomeLayout.keyForShelf(shelf.title, YtMusicRepository.RECENT_TITLE)
            val title = when {
                key == HomeLayout.RECENTS -> recentsTitle
                shelf === dial -> speedDialTitle
                else -> shelf.title
            }
            add(HomeSectionPref(key, title))
            if (index == 0 && !moodsHidden) add(moods)
        }
        if (shelves.isEmpty() && !moodsHidden) add(moods)
    }.distinctBy { it.key }
}

/** Puts a link on the clipboard, which is what a desktop has for the phone's share sheet. */
internal fun PhoneShell.share(url: String) {
    DesktopExternalLinks.copy(url)
    notify("Link copied")
}
