package com.music.bitchord.desktop.shell

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Rect
import com.music.bitchord.R
import com.music.bitchord.data.model.BrowseType
import com.music.bitchord.data.model.PlaybackSourceType
import com.music.bitchord.data.model.SearchFilter
import com.music.bitchord.data.model.SearchResult
import com.music.bitchord.data.model.ShelfItem
import com.music.bitchord.data.model.Song
import com.music.bitchord.data.model.UiState
import com.music.bitchord.data.model.TopPickKind
import com.music.bitchord.data.TopPicks
import com.music.bitchord.data.innertube.InnertubeParser
import com.music.bitchord.data.YtMusicRepository
import com.music.bitchord.data.model.TopPick
import com.music.bitchord.data.model.TopPickMood
import com.music.bitchord.data.model.UserPlaylist
import com.music.bitchord.desktop.DesktopListenTogether
import com.music.bitchord.desktop.DesktopQueueSource
import com.music.bitchord.download.DownloadTarget
import com.music.bitchord.download.Downloads
import com.music.bitchord.ui.components.BrowseTarget
import com.music.bitchord.ui.components.HeldItem
import com.music.bitchord.ui.components.LongPressOrigin
import com.music.bitchord.ui.components.MenuAnchor
import com.music.bitchord.ui.components.QueueActionNotice
import com.music.bitchord.ui.navigation.AppRoute
import com.music.bitchord.ui.player.PlayerDock
import com.music.bitchord.ui.replay.ReplayStoryPage
import com.music.bitchord.data.stats.ReplaySummary
import com.music.bitchord.data.model.isUnresolvedSpotify
import com.music.bitchord.data.settings.AppSettings
import kotlinx.coroutines.CompletableDeferred
import com.music.bitchord.ui.screens.LocalFolderState
import com.music.bitchord.ui.screens.SPOTIFY_BROWSE_ID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal const val TAB_HOME = 0
internal const val TAB_EXPLORE = 1
internal const val TAB_RADIO = 2
internal const val TAB_LIBRARY = 3
internal const val TAB_SEARCH = 4

/**
 * Where the window is and what is up over it: the phone's `BitChordApp` state, held in a class so
 * the pages, the bars, the menus and the player can each be a composable of their own.
 */
@Stable
internal class PhoneShell(
    val scope: CoroutineScope,
    val pages: PhonePages,
    private val playerShown: () -> Boolean,
    setPlayerShown: (Boolean) -> Unit,
) {
    val navigator get() = pages.navigator

    /** The app of the frame being drawn; see [PhoneApp]. Set before anything here is called. */
    lateinit var app: PhoneApp

    var tab by mutableIntStateOf(TAB_HOME)

    /** The window is wide enough for the long bars, rather than the phone's floating ones. */
    var wide by mutableStateOf(false)

    // ── The player ──
    val dock = PlayerDock()
    val player = PlayerMotion(scope, dock, playerShown, setPlayerShown)
    val playerOpen: Boolean get() = playerShown()

    fun openPlayer() {
        if (app.song == null) return
        if (reduceMotion()) player.snap(true) else player.open()
    }

    fun closePlayer() {
        if (reduceMotion()) player.snap(false) else player.close()
    }

    private fun reduceMotion() = AppSettings.reduceAnimation.value

    // ── Where each page was left ──
    val homeList = LazyListState()
    val exploreList = LazyListState()
    val moodList = LazyListState()
    val mixesList = LazyListState()
    val libraryList = LazyListState()
    val searchList = LazyListState()
    val historyList = LazyListState()
    val replayList = LazyListState()
    val showAllGrid = LazyGridState()
    val moodsGrid = LazyGridState()
    val detailLists = HashMap<String, LazyListState>()
    val folders = HashMap<String, LocalFolderState>()

    fun detailList(browseId: String): LazyListState = detailLists.getOrPut(browseId) { LazyListState() }

    /** The search field over a track list; it does not follow anyone to the next page. */
    var detailSearching by mutableStateOf(false)
    var searchFocusRequested by mutableStateOf(false)

    // ── Menus ──
    var songActions by mutableStateOf<Song?>(null)
    var songMenuOrigin by mutableStateOf<HeldItem?>(null)
    var songMenuAnchor by mutableStateOf<Rect?>(null)
    var menuFromPlayer by mutableStateOf(false)
    var menuFromQueue by mutableStateOf(false)
    var menuFromHistory by mutableStateOf(false)

    var browseActions by mutableStateOf<BrowseTarget?>(null)
    var browseMenuOrigin by mutableStateOf<HeldItem?>(null)
    var browseMenuAnchor by mutableStateOf<Rect?>(null)
    var browseRenaming by mutableStateOf(false)

    var songSortOpen by mutableStateOf(false)
    var folderMenuOpen by mutableStateOf(false)

    // ── Prompts ──
    var artistPicker by mutableStateOf<Song?>(null)
    var playlistSongs by mutableStateOf<List<Song>?>(null)
    var playlistHeader by mutableStateOf<String?>(null)
    var creatingPlaylist by mutableStateOf(false)
    var homeLayoutOpen by mutableStateOf(false)
    var spotifyImportOpen by mutableStateOf(false)
    var updateOpen by mutableStateOf(false)
    var settingsPrompt by mutableStateOf<SettingsPrompt?>(null)

    var reorder by mutableStateOf<UserPlaylist?>(null)
    var reorderEntries by mutableStateOf<UiState<List<Song>>>(UiState.Loading)
    var reorderSaving by mutableStateOf(false)

    var lyricsOffsetOpen by mutableStateOf(false)

    var replaySummary by mutableStateOf<ReplaySummary?>(null)
    var replayLanding by mutableStateOf(ReplayStoryPage.INTRO)
    var replayStory by mutableStateOf<ReplayStoryPage?>(null)

    // ── The strip over the mini player ──
    var notice by mutableStateOf<QueueActionNotice?>(null)
        private set
    private var noticeId = 0

    fun notify(message: String) {
        val shown = QueueActionNotice(++noticeId, message)
        notice = shown
        scope.launch {
            delay(NOTICE_MS)
            if (notice?.id == shown.id) notice = null
        }
    }

    /** Whether a party's host has the music, saying so if they have. */
    fun refusedByHost(): Boolean {
        if (!DesktopListenTogether.state.value.controlsLocked) return false
        notify(text(R.string.listen_together_host_only_notice))
        return true
    }

    // ── Getting around ──

    /** Puts away whatever menu or card is up, topmost first; false when nothing is. */
    fun dismissTop(): Boolean {
        when {
            settingsPrompt != null -> settingsPrompt = null
            updateOpen -> updateOpen = false
            homeLayoutOpen -> homeLayoutOpen = false
            spotifyImportOpen -> spotifyImportOpen = false
            creatingPlaylist -> creatingPlaylist = false
            playlistSongs != null -> {
                playlistSongs = null
                finishPlaylistPrompt(false)
            }
            artistPicker != null -> artistPicker = null
            songActions != null -> songActions = null
            browseActions != null -> browseActions = null
            songSortOpen -> songSortOpen = false
            folderMenuOpen -> folderMenuOpen = false
            replayStory != null -> replayStory = null
            else -> return false
        }
        return true
    }

    fun selectTab(index: Int) {
        navigator.clear()
        app.openMood(null)
        tab = index
        if (index == TAB_SEARCH) {
            app.editQuery("")
            searchFocusRequested = true
        }
    }

    val canGoBack: Boolean
        get() = navigator.entries.isNotEmpty() || pages.stack.isNotEmpty() || app.mood != null || tab != TAB_HOME

    fun goBack() {
        if (reorder != null) {
            reorder = null
            return
        }
        if (navigator.pop()) return
        if (app.mood != null) app.openMood(null) else tab = TAB_HOME
    }

    fun openSettings() {
        closePlayer()
        if (AppRoute.Settings !in navigator) navigator.push(AppRoute.Settings)
    }

    fun openArtist(id: String?, name: String) {
        if (id != null) {
            pages.openDetail(id, name, text(R.string.artist), null, BrowseType.ARTIST)
            return
        }
        scope.launch {
            val found = YtMusicRepository.findArtistPageId(name).getOrNull()
            if (found != null) openArtist(found, name) else notify(text(R.string.couldnt_find, name))
        }
    }

    /** A page known by its name alone, as the listening record has it. */
    fun openByName(browseId: String?, name: String, subtitle: String?, type: BrowseType, artwork: String? = null) {
        if (browseId != null) {
            val credit = subtitle ?: text(if (type == BrowseType.ARTIST) R.string.artist else R.string.album)
            pages.openDetail(browseId, name, credit, artwork, type)
            return
        }
        scope.launch {
            val filter = if (type == BrowseType.ARTIST) SearchFilter.ARTISTS else SearchFilter.ALBUMS
            val hit = YtMusicRepository.search(listOfNotNull(name, subtitle).joinToString(" "), filter).getOrNull()
                ?.filterIsInstance<SearchResult.Browse>()?.firstOrNull()?.item
            if (hit == null) {
                notify(text(R.string.couldnt_find, name))
            } else {
                pages.openDetail(hit.browseId, hit.title, hit.subtitle, hit.thumbnailUrl ?: artwork, type)
            }
        }
    }

    fun openShelfItem(item: ShelfItem) {
        val id = item.browseId ?: return
        if (id == SPOTIFY_PAGE_LINK) {
            navigator.push(AppRoute.Spotify)
            return
        }
        pages.openDetail(id, item.title, item.subtitle, item.thumbnailUrl)
    }

    // ── Playing what a page offers ──

    /** A row flicked aside: next, or last, as Settings has it. */
    fun swipe(song: Song) =
        if (AppSettings.swipeToPlayNext.value) queueNext(listOf(song)) else queueLast(listOf(song))

    fun shelfSong(item: ShelfItem): Song? = item.videoId?.let { videoId ->
        Song(
            videoId = videoId,
            title = item.title,
            artist = InnertubeParser.artistFromSubtitle(item.subtitle),
            thumbnailUrl = item.thumbnailUrl,
            isVideo = item.isVideo,
        )
    }

    fun openTopPick(pick: TopPick, label: String) {
        val browseId = pick.browseId
        if (pick.kind == TopPickKind.LATEST_RELEASE && browseId != null) {
            pages.openDetail(browseId, pick.title, pick.artistName.orEmpty(), pick.images.firstOrNull())
            return
        }
        if (refusedByHost()) return
        val request = ++playRequest
        scope.launch {
            val songs = TopPicks.queue(pick).getOrNull().orEmpty()
            if (request != playRequest) return@launch
            if (songs.isEmpty()) {
                notify(text(R.string.couldnt_load_tracks))
                return@launch
            }
            app.playStation(
                songs.map {
                    it.copy(
                        radioName = label,
                        playbackSource = label,
                        playbackSourceType = PlaybackSourceType.HOME,
                        playbackSourceId = pick.watch?.playlistId ?: pick.mood?.name,
                    )
                },
            )
        }
    }

    private var playRequest = 0

    fun playMood(mood: TopPickMood, title: String) {
        val hints = pages.topPicks?.firstOrNull { it.kind == TopPickKind.MOOD }?.hints
        openTopPick(if (hints != null) TopPicks.moodStation(mood, hints) else TopPicks.moodStation(mood), title)
    }

    fun queueNext(songs: List<Song>) = queue(songs, next = true)

    fun queueLast(songs: List<Song>) = queue(songs, next = false)

    private fun queue(songs: List<Song>, next: Boolean) {
        if (refusedByHost()) return
        if (songs.isEmpty()) {
            notify(text(R.string.couldnt_load_tracks))
            return
        }
        if (next) app.queueNext(songs) else app.queueLast(songs)
        notify(
            when {
                songs.size > 1 ->
                    plural(if (next) R.plurals.songs_will_play_next else R.plurals.songs_added_to_queue, songs.size)
                next -> text(R.string.song_will_play_next)
                else -> text(R.string.song_added_to_queue)
            },
        )
    }

    fun download(songs: List<Song>, target: DownloadTarget?) {
        val cover = target?.thumbnailUrl
        // An album page bills its artwork once, in the header, and a file saved without a cover
        // never gets one afterwards.
        val covered = songs.filterNot { it.isUnresolvedSpotify }.map { song ->
            if (song.thumbnailUrl.isNullOrBlank() && !cover.isNullOrBlank()) song.copy(thumbnailUrl = cover) else song
        }
        if (covered.isEmpty()) return
        val missing = covered.filter { it.videoId !in Downloads.saved.value }
        target?.let {
            Downloads.rememberCollection(it, covered)
            Downloads.markRequested(it.id, covered.map(Song::videoId))
        }
        app.download(missing)
        notify(
            when {
                missing.isEmpty() -> text(R.string.already_downloaded)
                else -> plural(R.plurals.downloading_song_count, missing.size)
            },
        )
    }

    // ── Playlists ──

    private var playlistAnswer: CompletableDeferred<Boolean>? = null

    /** Asks which playlist [songs] go to; [header] is the release they are, when they are one. */
    fun addToPlaylist(songs: List<Song>, header: String?) {
        if (songs.isEmpty()) return
        playlistHeader = header
        playlistSongs = songs
    }

    /** The same, waited on: the queue keeps its selection when the question is dismissed. */
    suspend fun askForPlaylist(songs: List<Song>): Boolean {
        if (playlistSongs != null || songs.isEmpty()) return false
        val answer = CompletableDeferred<Boolean>()
        playlistAnswer = answer
        addToPlaylist(songs, null)
        return answer.await()
    }

    fun finishPlaylistPrompt(done: Boolean) {
        playlistAnswer?.complete(done)
        playlistAnswer = null
    }

    fun startReorder(playlist: UserPlaylist) {
        if (pages.stack.lastOrNull()?.browseId != playlist.browseId) {
            pages.openDetail(
                playlist.browseId,
                playlist.title,
                playlist.subtitle,
                playlist.thumbnailUrl,
                BrowseType.PLAYLIST,
            )
        }
        detailSearching = false
        reorder = playlist
        reorderEntries = UiState.Loading
        reorderSaving = false
        scope.launch {
            val entries = pages.playlistEntries(playlist)
            if (reorder != playlist) return@launch
            reorderEntries = entries.fold(
                onSuccess = { UiState.Success(it) },
                onFailure = { UiState.Error(text(R.string.failed)) },
            )
        }
    }

    // ── The queue ──

    var queueNotice by mutableStateOf<QueueActionNotice?>(null)
        private set
    private var queueUndo: (() -> Unit)? = null

    /** Takes tracks out of the queue, with a way back for as long as the notice stands. */
    fun removeFromQueue(at: List<Int>) {
        if (at.isEmpty() || refusedByHost()) return
        val restore = app.queueRestorer()
        val removed = at.mapNotNull { app.queue.getOrNull(it) }
        at.sortedDescending().forEach(app::removeFromQueue)
        queueUndo = restore
        val shown = QueueActionNotice(
            ++noticeId,
            if (removed.size == 1) {
                text(R.string.queue_removed_song, removed.first().title)
            } else {
                plural(R.plurals.queue_removed_count, removed.size)
            },
        )
        queueNotice = shown
        scope.launch {
            delay(UNDO_MS)
            if (queueNotice?.id == shown.id) {
                queueNotice = null
                queueUndo = null
            }
        }
    }

    fun undoQueueEdit() {
        queueUndo?.invoke()
        queueUndo = null
        queueNotice = null
    }

    // ── Opening menus ──

    fun openSongMenu(song: Song) {
        menuFromPlayer = false
        menuFromQueue = false
        songMenuOrigin = LongPressOrigin.consume()
        songMenuAnchor = MenuAnchor.consume()
        songActions = song
    }

    fun openBrowseMenu(target: BrowseTarget) {
        browseMenuOrigin = LongPressOrigin.consume()
        browseMenuAnchor = MenuAnchor.consume()
        browseRenaming = false
        browseActions = target
    }

    /** A card held or right-clicked: a track's menu, or the release's. */
    fun openShelfMenu(item: ShelfItem) {
        shelfSong(item)?.let {
            openSongMenu(it)
            return
        }
        val id = item.browseId ?: return
        val type = PhonePages.browseTypeOf(id, BrowseType.PLAYLIST)
        if (type == BrowseType.ARTIST) return
        openBrowseMenu(
            BrowseTarget(
                browseId = id,
                title = item.title,
                subtitle = item.subtitle,
                thumbnailUrl = item.thumbnailUrl,
                type = type,
                downloadId = downloadIdFor(id),
            ),
        )
    }

    fun downloadIdFor(id: String?): String? =
        id?.let { Downloads.recordIdOf(it) ?: it }?.takeIf { it in Downloads.collections.value }

    /** Runs [action] on every track of [target], reading the ones its card did not carry. */
    fun withSongs(target: BrowseTarget, action: (List<Song>) -> Unit) {
        fun stamped(songs: List<Song>) = songs.map { song ->
            song.copy(
                albumName = song.albumName ?: target.title.takeIf { target.type == BrowseType.ALBUM },
                playbackSource = target.title,
                playbackSourceType = PlaybackSourceType.BROWSE,
                playbackSourceId = target.browseId,
            )
        }
        if (target.songs.isNotEmpty()) {
            action(stamped(target.songs))
            return
        }
        val id = target.browseId ?: return
        scope.launch {
            pages.collectSongs(id, target.thumbnailUrl).fold(
                onSuccess = { songs -> if (songs.isEmpty()) notify(text(R.string.couldnt_load_tracks)) else action(stamped(songs)) },
                onFailure = { notify(text(R.string.couldnt_load_tracks)) },
            )
        }
    }

    fun source(title: String, type: PlaybackSourceType, id: String? = null) = DesktopQueueSource(title, type, id)

    private companion object {
        const val NOTICE_MS = 3_000L
        const val UNDO_MS = 5_000L
    }
}

internal fun plural(id: Int, count: Int, vararg arguments: Any?): String =
    com.music.bitchord.phone.PhoneResources.plural(id, count, *arguments.ifEmpty { arrayOf<Any?>(count) })

/** The Library's row for the Spotify account, as the phone names it. */
internal const val SPOTIFY_PAGE_LINK = SPOTIFY_BROWSE_ID
