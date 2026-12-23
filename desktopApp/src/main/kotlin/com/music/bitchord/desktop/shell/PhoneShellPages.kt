package com.music.bitchord.desktop.shell

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.music.bitchord.R
import com.music.bitchord.data.innertube.InnertubeParser
import com.music.bitchord.data.YtMusicRepository
import com.music.bitchord.data.model.BrowseType
import com.music.bitchord.data.model.DetailPage
import com.music.bitchord.data.model.EntityType
import com.music.bitchord.data.model.PlaybackSourceType
import com.music.bitchord.data.model.ShelfItem
import com.music.bitchord.data.model.Song
import com.music.bitchord.data.model.UiState
import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.data.settings.LibraryViewType
import com.music.bitchord.data.settings.LocalMusicSort
import com.music.bitchord.data.settings.SongSort
import com.music.bitchord.data.model.withoutVideos
import com.music.bitchord.desktop.DesktopLocalMusic
import com.music.bitchord.desktop.DesktopQueueSource
import com.music.bitchord.download.Downloads
import com.music.bitchord.phone.android.content.Context
import androidx.compose.ui.res.stringResource
import com.music.bitchord.ui.components.BrowseTarget
import com.music.bitchord.ui.components.DownloadManagerPage
import com.music.bitchord.ui.components.ReorderPlaylistPage
import com.music.bitchord.ui.components.topBarHeight
import com.music.bitchord.ui.navigation.AppRoute
import com.music.bitchord.ui.replay.ReplayScreen
import com.music.bitchord.ui.replay.rememberReplayState
import com.music.bitchord.ui.screens.DetailScreen
import com.music.bitchord.ui.screens.ExploreScreen
import com.music.bitchord.ui.screens.HistoryScreen
import com.music.bitchord.ui.screens.HomeScreen
import com.music.bitchord.ui.screens.LibraryGridPage
import com.music.bitchord.ui.screens.LibraryReplayEntry
import com.music.bitchord.ui.screens.LibraryScreen
import com.music.bitchord.ui.screens.LocalFolder
import com.music.bitchord.ui.screens.LocalFolderState
import com.music.bitchord.ui.screens.LocalFolderTab
import com.music.bitchord.ui.screens.MixesScreen
import com.music.bitchord.ui.screens.MoodGenrePlaylistsScreen
import com.music.bitchord.ui.screens.MoodGridPage
import com.music.bitchord.ui.screens.SearchScreen
import com.music.bitchord.ui.screens.SegmentedControl
import com.music.bitchord.ui.screens.SpotifyLibraryScreen
import com.music.bitchord.ui.screens.libraryDeviceItems
import com.music.bitchord.ui.screens.libraryLinks
import com.music.bitchord.ui.replay.cards
import com.music.bitchord.data.spotify.SPOTIFY_PAGE_PREFIX
import kotlinx.coroutines.launch

// ── Tabs ──

@Composable
internal fun PhoneTab(shell: PhoneShell, app: PhoneApp, tab: Int, padding: PaddingValues, artworkMotion: Boolean) {
    when (tab) {
        TAB_HOME -> HomeTab(shell, app, padding, artworkMotion)
        TAB_EXPLORE -> ExploreTab(shell, app, padding)
        TAB_RADIO -> RadioTab(shell, app, padding)
        TAB_LIBRARY -> LibraryTab(shell, app, padding)
        else -> SearchTab(shell, app, padding)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun HomeTab(shell: PhoneShell, app: PhoneApp, padding: PaddingValues, artworkMotion: Boolean) {
    val pages = shell.pages
    val hideVideos by AppSettings.hideHomeVideos.collectAsState()
    val hideRecents by AppSettings.hideRecents.collectAsState()
    val hideTopPicks by AppSettings.hideTopPicks.collectAsState()
    val hideChips by AppSettings.hideHomeChips.collectAsState()
    val hideMoods by AppSettings.hideHomeMoods.collectAsState()
    val layout by AppSettings.homeLayout.collectAsState()
    val chip = pages.chip
    val feed = if (chip != null) pages.chipFeed else app.home
    val shown = remember(feed, hideVideos, hideRecents, chip) {
        val loaded = (feed as? UiState.Success)?.data ?: return@remember feed
        val withRecents = if (hideRecents && chip == null) {
            loaded.filterNot { it.title == YtMusicRepository.RECENT_TITLE }
        } else {
            loaded
        }
        UiState.Success(if (hideVideos) withRecents.withoutVideos() else withRecents)
    }
    LaunchedEffect(app.signedIn, hideTopPicks) { if (!hideTopPicks) pages.refreshTopPicksIfStale() }

    HomeScreen(
        state = shown,
        listState = shell.homeList,
        currentSong = app.song,
        isPlaying = app.isPlaying,
        // The heading is the wordmark alone, and the long top bar has that already.
        title = if (shell.wide) null else stringResource(R.string.listen_now),
        signedIn = app.signedIn,
        onSignIn = app::signIn,
        onItemClick = { item, shelfTitle ->
            val song = shell.shelfSong(item)
            if (song != null) {
                app.playRadio(song, DesktopQueueSource(shelfTitle, PlaybackSourceType.HOME))
            } else {
                shell.openShelfItem(item)
            }
        },
        onItemLongPress = shell::openShelfMenu,
        onRetry = { if (chip != null) pages.selectChip(chip) else app.loadHome() },
        refreshing = false,
        onRefresh = app::loadHome,
        pullState = rememberPullToRefreshState(),
        contentPadding = padding,
        onLoadMore = if (chip != null) pages::loadMoreChip else app::loadMoreHome,
        loadingMore = if (chip != null) pages.chipLoadingMore else app.homeLoadingMore,
        chips = pages.chips,
        selectedChip = chip,
        onChipSelect = if (hideChips) {
            null
        } else {
            {
                pages.selectChip(it)
                shell.scope.launch { shell.homeList.scrollToItem(0) }
            }
        },
        recentlyPlayedLoading = app.homeRecentsLoading && !hideRecents,
        topPicks = pages.topPicks,
        topPicksLoading = pages.topPicksLoading,
        listenerName = app.account?.name,
        onTopPickClick = if (hideTopPicks) null else shell::openTopPick,
        onMoodClick = if (hideMoods) null else shell::playMood,
        onMoodsShowAll = { shell.navigator.push(AppRoute.Moods) },
        artworkMotion = artworkMotion,
        replayYear = null,
        homeLayout = layout,
        onTopPickLongPress = { pick ->
            pick.browseId?.let { id ->
                shell.openShelfMenu(
                    ShelfItem(
                        title = pick.title,
                        subtitle = pick.artistName.orEmpty(),
                        thumbnailUrl = pick.images.firstOrNull(),
                        videoId = null,
                        browseId = id,
                    ),
                )
            }
        },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ExploreTab(shell: PhoneShell, app: PhoneApp, padding: PaddingValues) {
    LaunchedEffect(Unit) { if (app.explore !is UiState.Success) app.loadExplore() }
    val mood = app.mood
    if (mood == null) {
        ExploreScreen(
            state = app.explore,
            listState = shell.exploreList,
            onCategoryClick = {
                shell.scope.launch { shell.moodList.scrollToItem(0) }
                app.openMood(it)
            },
            onRetry = app::loadExplore,
            refreshing = false,
            onRefresh = app::loadExplore,
            pullState = rememberPullToRefreshState(),
            contentPadding = padding,
        )
        return
    }
    MoodGenrePlaylistsScreen(
        title = mood.title,
        state = app.moodShelves,
        listState = shell.moodList,
        onItemClick = { item ->
            val song = shell.shelfSong(item)
            if (song != null) {
                app.playRadio(song, DesktopQueueSource(mood.title, PlaybackSourceType.EXPLORE, mood.browseId))
            } else {
                shell.openShelfItem(item)
            }
        },
        onRetry = { app.openMood(mood) },
        contentPadding = padding,
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RadioTab(shell: PhoneShell, app: PhoneApp, padding: PaddingValues) {
    LaunchedEffect(app.signedIn, app.account) { shell.pages.onMixesShown() }
    MixesScreen(
        title = stringResource(R.string.radio),
        state = shell.pages.mixes,
        signedIn = app.signedIn,
        listState = shell.mixesList,
        onItemClick = shell::openShelfItem,
        onItemLongPress = shell::openShelfMenu,
        onRetry = { shell.scope.launch { shell.pages.loadMixes() } },
        onSignIn = app::signIn,
        refreshing = false,
        onRefresh = { shell.scope.launch { shell.pages.loadMixes() } },
        pullState = rememberPullToRefreshState(),
        contentPadding = padding,
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun LibraryTab(shell: PhoneShell, app: PhoneApp, padding: PaddingValues) {
    LaunchedEffect(Unit) { app.onLibraryShown() }
    val saved by Downloads.saved.collectAsState()
    val collections by Downloads.collections.collectAsState()
    val releases = remember(saved, collections) { Downloads.savedReleases() }
    val kept = app.localPlaylists.map { playlist ->
        ShelfItem(
            title = playlist.title,
            subtitle = stringResource(R.string.local_playlist_subtitle, playlist.songs.size),
            thumbnailUrl = playlist.songs.firstNotNullOfOrNull { it.thumbnailUrl },
            videoId = null,
            browseId = playlist.browseId,
        )
    }
    val (replay, _) = rememberReplayState(active = true, pageOpen = false)
    LibraryScreen(
        signedIn = app.signedIn,
        state = app.library,
        listState = shell.libraryList,
        onShelfItemClick = shell::openShelfItem,
        onShelfItemLongPress = shell::openShelfMenu,
        onNewPlaylist = { shell.creatingPlaylist = true },
        onImportSpotifyPlaylist = { shell.spotifyImportOpen = true },
        onShowAll = { shell.navigator.push(AppRoute.LibraryShowAll(it)) },
        replay = {
            LibraryReplayEntry(
                cards = remember(replay.summary) { replay.summary?.cards(Context).orEmpty() },
                loading = replay.loading,
                holder = app.account?.name.orEmpty(),
                memberSince = replay.memberSince,
                onOpenReplay = {
                    shell.replayLanding = it
                    shell.navigator.push(AppRoute.Replay)
                },
            )
        },
        onSignIn = app::signIn,
        onRetry = app::loadLibrary,
        refreshing = false,
        onRefresh = app::loadLibrary,
        pullState = rememberPullToRefreshState(),
        contentPadding = padding,
        links = libraryLinks(),
        deviceItems = libraryDeviceItems(releases) + kept,
    )
}

@Composable
private fun SearchTab(shell: PhoneShell, app: PhoneApp, padding: PaddingValues) {
    val label = stringResource(R.string.search)
    var source by remember { mutableIntStateOf(0) }
    val query = app.query
    // The phone's Library half: what is on this computer and in the listener's own playlists.
    val local by androidx.compose.runtime.produceState(emptyList<Song>(), source, query, app.localPlaylists) {
        val term = query.trim()
        value = if (source == 0 || term.isEmpty()) emptyList() else shell.pages.searchKept(term)
    }
    fun playHit(song: Song) {
        app.recordSearch(song)
        app.playRadio(song, DesktopQueueSource(label, PlaybackSourceType.SEARCH))
    }
    SearchScreen(
        query = query,
        onQueryChange = app::editQuery,
        filter = app.searchFilter,
        currentSong = app.song,
        isPlaying = app.isPlaying,
        onFilterChange = app::setSearchFilter,
        results = app.searchResults,
        loadingMore = false,
        onLoadMore = {},
        listState = shell.searchList,
        scrollResetTrigger = app.searchScrollReset,
        focusRequested = shell.searchFocusRequested,
        onFocusHandled = { shell.searchFocusRequested = false },
        onSongClick = { songs, index -> songs.getOrNull(index)?.let(::playHit) },
        onSongLongPress = shell::openSongMenu,
        onSongSwipe = shell::swipe,
        onTopResultPlay = ::playHit,
        onTopResultPlaylist = { song ->
            app.recordSearch(song)
            shell.addToPlaylist(listOf(song), null)
        },
        onBrowseClick = { item ->
            app.recordSearch(item)
            shell.pages.openDetail(item.browseId, item.title, item.subtitle, item.thumbnailUrl, item.type)
        },
        onBrowseLongPress = { item ->
            if (item.type != BrowseType.ARTIST) {
                shell.openBrowseMenu(
                    BrowseTarget(
                        browseId = item.browseId,
                        title = item.title,
                        subtitle = item.subtitle,
                        thumbnailUrl = item.thumbnailUrl,
                        type = item.type,
                        downloadId = shell.downloadIdFor(item.browseId),
                    ),
                )
            }
        },
        history = app.searchHistory,
        suggestions = app.searchSuggestions,
        typeaheadResults = app.searchTypeahead,
        onSubmit = app::submitSearch,
        onSuggestionClick = app::searchFor,
        onHistoryClick = { entity ->
            if (entity.entityType == EntityType.TRACK) {
                app.playRadio(
                    Song(
                        videoId = entity.id,
                        title = entity.title,
                        artist = entity.subtitle,
                        thumbnailUrl = entity.artworkUrl,
                    ),
                    DesktopQueueSource(label, PlaybackSourceType.SEARCH),
                )
            } else {
                shell.pages.openDetail(entity.id, entity.title, entity.subtitle, entity.artworkUrl)
            }
        },
        onHistoryRemove = app::removeSearch,
        onHistoryClear = app::clearSearchHistory,
        onTypeaheadLongPress = shell::openSongMenu,
        contentPadding = padding,
        topPadding = topBarHeight() + 4.dp + (if (shell.wide) WIDE_SEARCH_ROW else 0.dp),
        showField = false,
        sourceSwitcher = {
            SegmentedControl(
                options = listOf(stringResource(R.string.search_source_youtube), stringResource(R.string.library)),
                selectedIndex = source,
                onSelect = { source = it },
            )
        },
        searchingLibrary = source == 1,
        libraryResults = UiState.Success(local),
        onLibrarySongClick = { songs, index ->
            app.playSongs(
                songs,
                index,
                DesktopQueueSource(text(R.string.local_music), PlaybackSourceType.BROWSE, LOCAL_MUSIC_PAGE),
            )
        },
    )
}

// ── Pages pushed over the tabs ──

@Composable
internal fun PhoneRoute(shell: PhoneShell, app: PhoneApp, route: AppRoute, padding: PaddingValues, windowWidth: Dp) {
    val navigator = shell.navigator
    when (route) {
        AppRoute.History -> {
            val label = stringResource(R.string.history)
            LaunchedEffect(app.signedIn) { shell.pages.loadHistory() }
            HistoryScreen(
                // Signed out, the phone has nothing to show; this computer remembers its own.
                state = if (app.signedIn || app.recentSongs.isEmpty()) shell.pages.history else UiState.Success(app.recentSongs),
                listState = shell.historyList,
                currentSong = app.song,
                isPlaying = app.isPlaying,
                onSongClick = { songs, index ->
                    app.playSongs(songs, index, DesktopQueueSource(label, PlaybackSourceType.HISTORY))
                },
                onSongLongPress = { song ->
                    shell.openSongMenu(song)
                    shell.menuFromHistory = true
                },
                onSongSwipe = shell::swipe,
                onRetry = shell.pages::loadHistory,
                contentPadding = padding,
            )
        }
        is AppRoute.LibraryShowAll -> LibraryGridPage(
            shelf = route.shelf,
            gridState = shell.showAllGrid,
            onItemClick = shell::openShelfItem,
            onItemLongPress = shell::openShelfMenu,
            // Only the Playlists shelf can grow one.
            onNewPlaylist = if (route.shelf.title == YtMusicRepository.PLAYLISTS_SHELF) {
                { shell.creatingPlaylist = true }
            } else {
                null
            },
            contentPadding = padding,
        )
        AppRoute.Moods -> MoodGridPage(gridState = shell.moodsGrid, onClick = shell::playMood, contentPadding = padding)
        AppRoute.Replay -> ReplayRoute(shell, app, padding)
        AppRoute.Spotify -> SpotifyLibraryScreen(
            onOpenPlaylist = { playlist ->
                shell.pages.openDetail(
                    browseId = SPOTIFY_PAGE_PREFIX + playlist.id,
                    title = playlist.name,
                    subtitle = playlist.owner ?: text(R.string.spotify),
                    thumbnailUrl = playlist.imageUrl,
                    type = BrowseType.PLAYLIST,
                )
            },
            onOpenLogin = app.settings::signInToSpotify,
            onOpenTokenSetup = app.settings::openSpotifyToken,
            contentPadding = padding,
        )
        AppRoute.Downloads -> DownloadManagerPage(onCleared = { navigator.pop() }, contentPadding = padding)
        else -> PhoneSettingsRoute(shell, app, route, padding, windowWidth)
    }
}

@Composable
private fun ReplayRoute(shell: PhoneShell, app: PhoneApp, padding: PaddingValues) {
    val label = stringResource(R.string.replay)
    val (replay, setPeriod) = rememberReplayState(active = true, pageOpen = true)
    shell.replaySummary = replay.summary
    ReplayScreen(
        state = replay,
        holder = app.account?.name.orEmpty(),
        onPeriodChange = setPeriod,
        onOpenStory = { shell.replayStory = it },
        onPlaySong = { app.playRadio(it, DesktopQueueSource(label, PlaybackSourceType.REPLAY)) },
        onOpenArtist = { id, name -> shell.openByName(id, name, null, BrowseType.ARTIST) },
        onOpenAlbum = { id, title, artist, art -> shell.openByName(id, title, artist, BrowseType.ALBUM, art) },
        onShare = { shell.replayStory = com.music.bitchord.ui.replay.ReplayStoryPage.SUMMARY },
        contentPadding = padding,
        listState = shell.replayList,
        landingPage = shell.replayLanding,
    )
}

// ── Albums, playlists, artists and the folders on this computer ──

@Composable
internal fun PhoneDetail(shell: PhoneShell, app: PhoneApp, page: DetailPage, padding: PaddingValues) {
    val pages = shell.pages
    val sorts by AppSettings.detailSongSorts.collectAsState()
    val listState = remember(page.browseId) { shell.detailList(page.browseId) }
    val shelf = (shell.navigator.visibleRoute() as? AppRoute.ArtistShelf)?.takeIf { it.browseId == page.browseId }?.shelf

    fun withAlbum(song: Song): Song =
        if (page.type == BrowseType.ALBUM) song.copy(albumName = song.albumName ?: page.title) else song

    fun play(songs: List<Song>, index: Int, shuffled: Boolean?) {
        if (songs.isEmpty() || shell.refusedByHost()) return
        app.playSongs(
            songs.map(::withAlbum),
            index,
            DesktopQueueSource(page.title, PlaybackSourceType.BROWSE, page.browseId),
            shuffled,
        )
    }

    val reordering = shell.reorder?.takeIf { it.browseId == page.browseId }
    DetailScreen(
        page = page,
        currentSong = app.song,
        isPlaying = app.isPlaying,
        listState = listState,
        activeShelf = shelf,
        onActiveShelfChange = { next ->
            if (next != null) shell.navigator.push(AppRoute.ArtistShelf(page.browseId, next)) else shell.navigator.pop()
        },
        onSongClick = { songs, index -> play(songs, index, null) },
        onSongLongPress = { shell.openSongMenu(withAlbum(it)) },
        onSongSwipe = { shell.swipe(withAlbum(it)) },
        onPlay = { play(it, 0, shuffled = false) },
        onShuffle = { songs -> if (songs.isNotEmpty()) play(songs, songs.indices.random(), shuffled = true) },
        onSectionItemClick = { item ->
            val video = shell.shelfSong(item)?.takeIf { item.browseId == null }
            if (video != null) {
                app.playRadio(video, DesktopQueueSource(page.title, PlaybackSourceType.BROWSE, page.browseId))
            } else {
                item.browseId?.let { pages.openDetail(it, item.title, item.subtitle, item.thumbnailUrl, BrowseType.ALBUM) }
            }
        },
        onSectionItemLongPress = shell::openShelfMenu,
        searching = shell.detailSearching && page.browseId == pages.stack.lastOrNull()?.browseId,
        onSearchingChange = { shell.detailSearching = it },
        onArtistClick = { id, name -> shell.openArtist(id, name) },
        onAddSuggested = { pages.addSuggestedSong(page.browseId, it) },
        onToggleLibrary = if (app.signedIn) ({ pages.toggleLibrary(page.browseId) }) else null,
        onToggleSubscription = if (app.signedIn) ({ pages.toggleSubscription(page.browseId) }) else null,
        releaseLibrary = pages.releaseLibrary,
        onLoadReleaseLibrary = pages::loadReleaseLibrary,
        onToggleReleaseLibrary = if (app.signedIn) pages::toggleReleaseLibrary else null,
        songSort = sorts[page.browseId] ?: SongSort.DEFAULT,
        folder = if (page.browseId.isDeviceFolder()) folderOf(shell, app, page) else null,
        contentPadding = padding,
        reorder = if (reordering == null) {
            null
        } else {
            { palette ->
                ReorderPlaylistPage(
                    playlist = reordering,
                    entries = shell.reorderEntries,
                    saving = shell.reorderSaving,
                    palette = palette,
                    contentPadding = PaddingValues(bottom = padding.calculateBottomPadding()),
                    onClose = { shell.reorder = null },
                    onSave = { reordered ->
                        val original = (shell.reorderEntries as? UiState.Success)?.data.orEmpty()
                        shell.reorderSaving = true
                        shell.scope.launch {
                            val saved = pages.reorderPlaylist(reordering, original, reordered)
                            shell.reorderSaving = false
                            shell.notify(text(if (saved) R.string.playlist_reordered else R.string.reorder_failed))
                            if (saved && shell.reorder == reordering) shell.reorder = null
                        }
                    },
                )
            }
        },
    )
}

@Composable
private fun folderOf(shell: PhoneShell, app: PhoneApp, page: DetailPage): LocalFolder {
    val isDownloads = page.browseId == LOCAL_DOWNLOADS_PAGE
    val songs = (page.songs as? UiState.Success)?.data.orEmpty()
    val kept by Downloads.collections.collectAsState()
    val collections = remember(songs, kept, isDownloads) {
        if (isDownloads) Downloads.collectionsAmong(songs) else emptyList()
    }
    return LocalFolder(
        state = shell.folders.getOrPut(page.browseId) { LocalFolderState() },
        sort = folderSort(page.browseId),
        viewType = folderViewType(page.browseId),
        collections = collections,
        selectable = isDownloads,
        onOpenGroup = shell.pages::openLocalGroup,
        onGroupLongPress = { group ->
            shell.openBrowseMenu(
                BrowseTarget(
                    browseId = group.browseId,
                    title = group.title,
                    subtitle = group.subtitle,
                    thumbnailUrl = group.thumbnailUrl,
                    type = group.type,
                    songs = group.songs,
                    downloadId = group.downloadId,
                ),
            )
        },
        onDelete = if (isDownloads) {
            { selected -> shell.scope.launch { selected.forEach { Downloads.delete(Context, it.videoId) } } }
        } else {
            null
        },
        tabs = LocalFolderTab.BASIC,
    )
}

@Composable
internal fun folderSort(browseId: String): LocalMusicSort {
    val downloads by AppSettings.downloadsSort.collectAsState()
    val local by AppSettings.localMusicSort.collectAsState()
    return if (browseId == LOCAL_DOWNLOADS_PAGE) downloads else local
}

@Composable
internal fun folderViewType(browseId: String): LibraryViewType {
    val downloads by AppSettings.downloadedMusicViewType.collectAsState()
    val local by AppSettings.localMusicViewType.collectAsState()
    return if (browseId == LOCAL_DOWNLOADS_PAGE) downloads else local
}

/** One of the folders on this computer, with their Songs, Artists and Albums tabs. */
internal fun String?.isDeviceFolder(): Boolean = this == LOCAL_DOWNLOADS_PAGE || this == LOCAL_MUSIC_PAGE
