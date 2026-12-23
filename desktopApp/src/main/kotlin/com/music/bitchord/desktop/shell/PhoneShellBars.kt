package com.music.bitchord.desktop.shell

import com.music.bitchord.sharedui.resources.Res
import com.music.bitchord.sharedui.resources.search_hint
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.History
import androidx.compose.material.icons.rounded.IosShare
import androidx.compose.material.icons.rounded.MoreHoriz
import androidx.compose.material.icons.rounded.Sort
import androidx.compose.material.icons.rounded.Upgrade
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.music.bitchord.R
import com.music.bitchord.data.model.BrowseType
import com.music.bitchord.data.model.DetailPage
import com.music.bitchord.data.model.UiState
import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.data.settings.LibrarySort
import com.music.bitchord.data.settings.LibraryViewType
import com.music.bitchord.data.settings.LocalMusicSort
import com.music.bitchord.data.settings.SongSort
import androidx.compose.ui.res.stringResource
import com.music.bitchord.ui.components.BottomFadeScrim
import com.music.bitchord.ui.components.BottomTab
import com.music.bitchord.ui.components.BrowseTarget
import com.music.bitchord.ui.components.FLOATING_BAR_MAX_WIDTH
import com.music.bitchord.ui.components.FloatingBarsTapGuard
import com.music.bitchord.ui.components.FloatingBottomBar
import com.music.bitchord.ui.components.FrostedTopBar
import com.music.bitchord.ui.components.GlassNavBar
import com.music.bitchord.ui.components.MiniPlayer
import com.music.bitchord.ui.components.QueueActionNoticeHost
import com.music.bitchord.ui.components.TopBarAccountButton
import com.music.bitchord.ui.components.TopBarDownloadButton
import com.music.bitchord.ui.components.TopFadeBlur
import com.music.bitchord.ui.components.menuAnchor
import com.music.bitchord.ui.components.optimizedHazeEffect
import com.music.bitchord.ui.icons.BitChordIcons
import com.music.bitchord.ui.navigation.AppRoute
import com.music.bitchord.ui.player.rememberMiniAutoMixArtwork
import com.music.bitchord.ui.components.SearchField
import com.music.bitchord.ui.screens.sortedForDetail
import com.music.bitchord.ui.theme.rememberArtworkPalette
import dev.chrisbanes.haze.HazeState
import dev.chrisbanes.haze.materials.ExperimentalHazeMaterialsApi
import dev.chrisbanes.haze.materials.HazeMaterials
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private fun DetailPage.isRelease() =
    (type == BrowseType.ALBUM || type == BrowseType.PLAYLIST) && !browseId.isDeviceFolder()

/** The colour the page's edges fade to: the cover's own on a release, the theme's elsewhere. */
@Composable
private fun chromePageColor(shell: PhoneShell): Color {
    val detail = shell.pages.stack.lastOrNull()
    val covered = shell.navigator.visibleEntry() != null ||
        detail == null || detail.browseId.isDeviceFolder() || detail.type == BrowseType.OTHER
    return if (covered) MaterialTheme.colorScheme.background else rememberArtworkPalette(detail?.thumbnailUrl).background
}

// ── Top ──

@Composable
internal fun BoxScope.PhoneTopEdge(shell: PhoneShell, glass: PhoneGlass) {
    val reduceBlur by AppSettings.reduceDynamicBlur.collectAsState()
    val progressive by AppSettings.progressiveBlur.collectAsState()
    val route = shell.navigator.visibleRoute()
    val detail = shell.pages.stack.lastOrNull()?.takeIf { route == null }
    val artistList = detail?.takeIf { it.type == BrowseType.ARTIST && !it.browseId.isDeviceFolder() }
        ?.let { shell.detailList(it.browseId) }
    val homeHeading = route == null && detail == null && shell.tab == TAB_HOME
    // An artist's photo and Home's heading stand under the bar bare, until they are scrolled past.
    val header = artistList ?: shell.homeList.takeIf { homeHeading }
    val start = if (artistList != null) TOP_FADE_START else 0f
    val ramp = if (artistList != null) TOP_FADE_RAMP else 1f
    val fade by remember(header, start, ramp) {
        derivedStateOf {
            val list = header ?: return@derivedStateOf 1f
            if (list.firstVisibleItemIndex > 0) return@derivedStateOf 1f
            val height = list.layoutInfo.visibleItemsInfo.firstOrNull { it.index == 0 }?.size?.toFloat()
                ?: return@derivedStateOf 0f
            ((list.firstVisibleItemScrollOffset - height * start) / (height * ramp)).coerceIn(0f, 1f)
        }
    }
    val color = chromePageColor(shell)
    if (reduceBlur || !glass.active || !progressive) {
        BottomFadeScrim(
            pageColor = color,
            modifier = Modifier.align(Alignment.TopCenter).rotate(180f).graphicsLayer { alpha = fade },
        )
    } else {
        TopFadeBlur(
            hazeState = glass.haze,
            pageColor = color,
            modifier = Modifier.align(Alignment.TopCenter).graphicsLayer { alpha = fade },
        )
    }
}

@Composable
private fun titleOf(shell: PhoneShell, app: PhoneApp, route: AppRoute?): String = when (route) {
    AppRoute.Spotify -> stringResource(R.string.spotify)
    AppRoute.Downloads -> stringResource(R.string.downloads)
    AppRoute.Discord -> "Discord"
    AppRoute.History -> stringResource(R.string.history)
    is AppRoute.LibraryShowAll -> route.shelf.title
    is AppRoute.ArtistShelf -> route.shelf.title
    AppRoute.Moods -> stringResource(R.string.find_your_mood)
    AppRoute.AccountScrobbling -> stringResource(R.string.account_scrobbling)
    AppRoute.Sources -> stringResource(R.string.sources)
    AppRoute.ListenTogether -> stringResource(R.string.listen_together)
    AppRoute.Equalizer -> stringResource(R.string.equalizer)
    AppRoute.Settings -> stringResource(R.string.settings)
    is AppRoute.SettingsSection -> stringResource(route.category.title)
    is AppRoute.SettingsChoice -> stringResource(route.choice.title)
    AppRoute.EqualizerPresets -> stringResource(R.string.equalizer_preset)
    AppRoute.Replay -> stringResource(R.string.replay)
    null -> shell.pages.stack.lastOrNull()?.title ?: app.mood?.title ?: when (shell.tab) {
        TAB_HOME -> stringResource(R.string.listen_now)
        TAB_EXPLORE -> stringResource(R.string.explore)
        TAB_RADIO -> stringResource(R.string.radio)
        TAB_LIBRARY -> stringResource(R.string.library)
        else -> stringResource(R.string.search)
    }
    else -> ""
}

/** What the top bar is about: the page on top, whichever kind it is. */
private class TopPage(shell: PhoneShell, app: PhoneApp) {
    private val shown = shell.navigator.visibleRoute()
    val shelf = shown as? AppRoute.ArtistShelf
    val route = shown.takeIf { shelf == null }
    val detail = shell.pages.stack.lastOrNull()?.takeIf { route == null }
    val mood = app.mood?.takeIf { shell.tab == TAB_EXPLORE && route == null && detail == null }
    val onSearch = shell.tab == TAB_SEARCH && route == null && detail == null
    val onBack: (() -> Unit)? = if (route != null || detail != null || mood != null) shell::goBack else null
}

/** The long bars of a wide window: the same tabs, buttons and player, laid out for a mouse. */
@Composable
internal fun BoxScope.WideBars(shell: PhoneShell, app: PhoneApp, glass: PhoneGlass, hasCaption: Boolean) {
    val page = TopPage(shell, app)
    val color = chromePageColor(shell)
    WidePlayerBar(shell, app, glass, color)
    WideTopBar(
        glass = glass,
        pageColor = color,
        tabs = phoneTabs(),
        selected = shell.tab,
        // The tab already showing goes back to its first page, then to the top of it.
        onSelect = { if (it == shell.tab && page.onBack == null) shell.tabToTop() else shell.selectTab(it) },
        onBack = page.onBack,
        captionInset = if (hasCaption) captionButtonsWidth() else 0.dp,
        search = if (page.onSearch) ({ TopSearchField(shell, app) }) else null,
        actions = { TopBarActions(shell, app, page.route, page.detail, page.shelf) },
    )
}

@Composable
internal fun BoxScope.PhoneTopBar(shell: PhoneShell, app: PhoneApp, glass: PhoneGlass) {
    val page = TopPage(shell, app)
    val shelf = page.shelf
    val route = page.route
    val detail = page.detail
    val mood = page.mood
    val onSearch = page.onSearch
    val detailEdge = with(LocalDensity.current) { DETAIL_TITLE_AT.toPx() }

    FrostedTopBar(
        title = shelf?.shelf?.title ?: titleOf(shell, app, route),
        transparentBackdrop = true,
        artworkPageChrome = true,
        backButtonHazeState = glass.haze,
        trailingTitle = if (detail != null && shelf != null) detail.title else null,
        scrolled = {
            when {
                route == AppRoute.Replay -> shell.replayList.scrolledPast(0f)
                route != null || shelf != null || mood != null || onSearch -> true
                detail != null -> shell.detailList(detail.browseId).scrolledPast(detailEdge)
                else -> shell.currentList().scrolledPast(24f)
            }
        },
        refreshing = false,
        pullFraction = { 0f },
        onBack = page.onBack,
        modifier = Modifier.align(Alignment.TopCenter),
        accessory = if (onSearch) ({ TopSearchField(shell, app) }) else null,
        actions = { TopBarActions(shell, app, route, detail, shelf) },
    )
}

private fun LazyListState.scrolledPast(offset: Float) =
    firstVisibleItemIndex > 0 || firstVisibleItemScrollOffset > offset

@Composable
private fun TopSearchField(shell: PhoneShell, app: PhoneApp) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(shell.searchFocusRequested) {
        if (!shell.searchFocusRequested) return@LaunchedEffect
        runCatching { focus.requestFocus() }
        shell.searchFocusRequested = false
    }
    SearchField(
        query = app.query,
        onQueryChange = app::editQuery,
        onSubmit = app::submitSearch,
        focusRequester = focus,
        placeholder = org.jetbrains.compose.resources.stringResource(Res.string.search_hint),
    )
}

@Composable
private fun TopBarActions(
    shell: PhoneShell,
    app: PhoneApp,
    route: AppRoute?,
    detail: DetailPage?,
    shelf: AppRoute.ArtistShelf?,
) {
    val navigator = shell.navigator
    val tint = MaterialTheme.colorScheme.onSurface
    if (route == null && detail == null && shell.tab == TAB_HOME) {
        app.update?.let { update ->
            IconButton(onClick = { shell.updateOpen = true }) {
                Icon(
                    Icons.Rounded.Upgrade,
                    contentDescription = stringResource(R.string.update_available, update.version),
                    tint = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
    if (route != null && AppRoute.Settings in navigator) return
    if (route == null && detail == null && shell.tab == TAB_LIBRARY) {
        IconButton(onClick = { navigator.push(AppRoute.History) }) {
            Icon(Icons.Rounded.History, stringResource(R.string.listening_history), tint = tint)
        }
    }
    if (route is AppRoute.LibraryShowAll) LibrarySortButton()
    val folder = detail?.browseId.isDeviceFolder()
    if (detail != null && (folder || detail.isRelease())) ReleaseActions(shell, detail, folder)
    if (detail != null && !folder && detail.type == BrowseType.ARTIST && shelf == null && detail.browseId.startsWith("UC")) {
        IconButton(onClick = { shell.share("https://music.youtube.com/channel/${detail.browseId}") }) {
            Icon(Icons.Rounded.IosShare, stringResource(R.string.share), tint = tint)
        }
    }
    if (route != AppRoute.Downloads) TopBarDownloadButton(onClick = { navigator.push(AppRoute.Downloads) })
    if (detail?.isRelease() != true) {
        TopBarAccountButton(
            account = app.account,
            onClick = { if (app.signedIn) app.settings.openAccounts() else navigator.push(AppRoute.Settings) },
        )
    }
}

@Composable
private fun LibrarySortButton() {
    val sort by AppSettings.librarySort.collectAsState()
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { open = true }) {
            Icon(Icons.Rounded.Sort, stringResource(R.string.sort_library), tint = MaterialTheme.colorScheme.onSurface)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            LibrarySort.entries.forEach { option ->
                DropdownMenuItem(
                    text = { Text(option.label()) },
                    trailingIcon = if (option == sort) ({ Icon(Icons.Rounded.Check, contentDescription = null) }) else null,
                    onClick = {
                        AppSettings.setLibrarySort(option)
                        open = false
                    },
                )
            }
        }
    }
}

@Composable
private fun ReleaseActions(shell: PhoneShell, detail: DetailPage, folder: Boolean) {
    val tint = MaterialTheme.colorScheme.onSurface
    val sorts by AppSettings.detailSongSorts.collectAsState()
    val songs = (detail.songs as? UiState.Success)?.data.orEmpty()
    if (songs.isNotEmpty()) {
        IconButton(onClick = { shell.detailSearching = !shell.detailSearching }) {
            Icon(
                if (shell.detailSearching) Icons.Rounded.Close else BitChordIcons.Search,
                stringResource(if (shell.detailSearching) R.string.close_search else R.string.search_this_list),
                tint = tint,
            )
        }
    }
    IconButton(onClick = { if (folder) shell.folderMenuOpen = true else shell.songSortOpen = true }) {
        Icon(
            Icons.Rounded.Sort,
            stringResource(if (folder) R.string.sort_music else R.string.sort_songs),
            tint = tint,
        )
    }
    if (folder || songs.isEmpty()) return
    IconButton(
        modifier = Modifier.menuAnchor(),
        onClick = {
            // Only a list loaded to its end can be acted on as it stands; the menu fetches the rest.
            val whole = if (detail.continuation == null) songs else emptyList()
            shell.openBrowseMenu(
                BrowseTarget(
                    browseId = detail.browseId,
                    title = detail.title,
                    subtitle = detail.subtitle,
                    thumbnailUrl = detail.thumbnailUrl,
                    type = detail.type,
                    songs = whole.sortedForDetail(sorts[detail.browseId] ?: SongSort.DEFAULT),
                    fromCard = false,
                    downloadId = shell.downloadIdFor(detail.browseId),
                ),
            )
        },
    ) {
        Icon(Icons.Rounded.MoreHoriz, stringResource(R.string.more), tint = tint)
    }
}

// ── Bottom ──

@Composable
private fun phoneTabs() = listOf(
    BottomTab(stringResource(R.string.home), BitChordIcons.Home),
    BottomTab(stringResource(R.string.explore), BitChordIcons.TabExplore),
    BottomTab(stringResource(R.string.radio), BitChordIcons.TabRadio),
    BottomTab(stringResource(R.string.library), BitChordIcons.TabLibrary),
    BottomTab(stringResource(R.string.search), BitChordIcons.TabSearch),
)

private fun PhoneShell.tabToTop() {
    val bare = navigator.visibleEntry() == null && pages.stack.isEmpty() && app.mood == null
    if (bare && tab != TAB_SEARCH) scope.launch { currentList().scrollToTopEased() }
}

@Composable
internal fun BoxScope.PhoneBottomBars(shell: PhoneShell, app: PhoneApp, glass: PhoneGlass) {
    val reduceMotion by AppSettings.reduceAnimation.collectAsState()
    val tabs = phoneTabs()
    BottomFadeScrim(
        withMiniPlayer = app.song != null,
        pageColor = chromePageColor(shell),
        modifier = Modifier.align(Alignment.BottomCenter),
    )
    val barsHeight = remember { mutableIntStateOf(0) }
    FloatingBarsTapGuard(barsHeight = { barsHeight.intValue }, modifier = Modifier.align(Alignment.BottomCenter))

    // The tab already showing, clicked again: back to the top of it.
    val toTop = shell::tabToTop
    val artwork = rememberMiniAutoMixArtwork(app.song, app.queue, app.queueIndex)
    val blocked: () -> Unit = { shell.refusedByHost() }
    val column = Modifier
        .align(Alignment.BottomCenter)
        .widthIn(max = FLOATING_BAR_MAX_WIDTH)
        .fillMaxWidth()
        .onSizeChanged { barsHeight.intValue = it.height }
    if (glass.active) {
        Column(column) {
            QueueActionNoticeHost(shell.notice)
            GlassNavBar(
                tabs = tabs,
                selectedIndex = shell.tab,
                onTabSelected = shell::selectTab,
                scrollConnection = glass.barScroll,
                song = app.song,
                isPlaying = app.isPlaying,
                isLoading = app.isLoading,
                animationsActive = !shell.playerOpen,
                onPlayPause = app::togglePlayPause,
                onNext = app::next,
                onPrevious = app::previous,
                onExpand = shell::openPlayer,
                controlsLocked = app.controlsLocked,
                onBlockedControl = blocked,
                dock = shell.dock,
                pull = shell.player.takeIf { !reduceMotion },
                modifier = Modifier.fillMaxWidth(),
                onActiveTabTap = toTop,
                autoMixArtwork = artwork,
            )
        }
        return
    }
    Column(column, horizontalAlignment = Alignment.CenterHorizontally) {
        QueueActionNoticeHost(shell.notice)
        app.song?.let { song ->
            MiniPlayer(
                song = song,
                isPlaying = app.isPlaying,
                isLoading = app.isLoading,
                animationsActive = !shell.playerOpen,
                hazeState = glass.haze,
                onPlayPause = app::togglePlayPause,
                onNext = app::next,
                onPrevious = app::previous,
                onExpand = shell::openPlayer,
                controlsLocked = app.controlsLocked,
                onBlockedControl = blocked,
                dock = shell.dock,
                pull = shell.player.takeIf { !reduceMotion },
                modifier = Modifier.fillMaxWidth(),
                autoMixArtwork = artwork,
            )
            Spacer(Modifier.height(8.dp))
        }
        FloatingBottomBar(
            tabs = tabs,
            selectedIndex = shell.tab,
            hazeState = glass.haze,
            onTabSelected = shell::selectTab,
            onActiveTabTap = toTop,
        )
    }
}

private suspend fun LazyListState.scrollToTopEased() {
    if (firstVisibleItemIndex == 0 && firstVisibleItemScrollOffset == 0) return
    val visible = layoutInfo.visibleItemsInfo
    if (visible.isEmpty()) return
    // A long way down, jump most of it and glide only the last stretch.
    if (firstVisibleItemIndex > FAR_LIST_THRESHOLD) {
        scrollToItem(FAR_LIST_THRESHOLD)
        delay(16)
    }
    val average = visible.sumOf { it.size }.toFloat() / visible.size
    animateScrollBy(
        -(average * firstVisibleItemIndex + firstVisibleItemScrollOffset),
        tween(SCROLL_TO_TOP_MS),
    )
    scrollToItem(0)
}

// ── The menus the bar's sort buttons drop ──

@Composable
internal fun PhoneTopMenus(shell: PhoneShell, app: PhoneApp, glass: PhoneGlass) {
    val detail = shell.pages.stack.lastOrNull()
    if (shell.songSortOpen && detail != null) {
        val sorts by AppSettings.detailSongSorts.collectAsState()
        val sort = sorts[detail.browseId] ?: SongSort.DEFAULT
        SortMenu(
            haze = glass.haze,
            selected = sort,
            // Only a page whose files carry track tags has anything to sort by track number.
            offerTrackNumber = (detail.songs as? UiState.Success)?.data.orEmpty().any { it.trackNumber != null },
            onSelect = {
                AppSettings.setDetailSongSort(detail.browseId, it)
                shell.songSortOpen = false
            },
            onFlipDate = {
                AppSettings.setDetailSongSort(
                    detail.browseId,
                    if (sort == SongSort.DATE_ADDED_DESC) SongSort.DATE_ADDED_ASC else SongSort.DATE_ADDED_DESC,
                )
            },
            onDismiss = { shell.songSortOpen = false },
        )
    }
    val folder = detail?.browseId?.takeIf { it.isDeviceFolder() }
    if (shell.folderMenuOpen && folder != null) {
        val downloads = folder == LOCAL_DOWNLOADS_PAGE
        val view = folderViewType(folder)
        FolderMenu(
            haze = glass.haze,
            sort = folderSort(folder),
            grid = view == LibraryViewType.GRID,
            onSort = {
                if (downloads) AppSettings.setDownloadsSort(it) else AppSettings.setLocalMusicSort(it)
                shell.folderMenuOpen = false
            },
            onToggleView = {
                val next = if (view == LibraryViewType.GRID) LibraryViewType.LIST else LibraryViewType.GRID
                if (downloads) AppSettings.setDownloadedMusicViewType(next) else AppSettings.setLocalMusicViewType(next)
                shell.folderMenuOpen = false
            },
            onDismiss = { shell.folderMenuOpen = false },
        )
    }
}

@Composable
private fun SortMenu(
    haze: HazeState,
    selected: SongSort,
    offerTrackNumber: Boolean,
    onSelect: (SongSort) -> Unit,
    onFlipDate: () -> Unit,
    onDismiss: () -> Unit,
) {
    MenuPanel(haze, onDismiss) {
        val byDate = selected == SongSort.DATE_ADDED_ASC || selected == SongSort.DATE_ADDED_DESC
        val rotation by animateFloatAsState(if (selected == SongSort.DATE_ADDED_ASC) 180f else 0f, tween(200))
        // Flipping the direction leaves the menu up, so the list is seen reordering behind it.
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .clickable(role = Role.Button, onClick = onFlipDate)
                .padding(horizontal = 20.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                stringResource(R.string.sort_date_added_toggle),
                style = MaterialTheme.typography.bodyLarge,
                modifier = Modifier.weight(1f),
            )
            if (byDate) {
                Icon(
                    Icons.Rounded.ArrowUpward,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.rotate(rotation),
                )
            }
        }
        SongSort.entries
            .filter { it != SongSort.DATE_ADDED_ASC && it != SongSort.DATE_ADDED_DESC }
            .filter { offerTrackNumber || it != SongSort.TRACK_NUMBER }
            .forEach { MenuRow(it.label(), checked = it == selected, onClick = { onSelect(it) }) }
    }
}

@Composable
private fun FolderMenu(
    haze: HazeState,
    sort: LocalMusicSort,
    grid: Boolean,
    onSort: (LocalMusicSort) -> Unit,
    onToggleView: () -> Unit,
    onDismiss: () -> Unit,
) {
    MenuPanel(haze, onDismiss) {
        MenuRow(
            label = stringResource(if (grid) R.string.switch_to_list_view else R.string.switch_to_grid_view),
            checked = false,
            onClick = onToggleView,
            icon = if (grid) BitChordIcons.ListView else BitChordIcons.GridView,
        )
        HorizontalDivider(
            modifier = Modifier.padding(vertical = 4.dp),
            thickness = 0.5.dp,
            color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.5f),
        )
        LocalMusicSort.entries.forEach { MenuRow(it.label(), checked = it == sort, onClick = { onSort(it) }) }
    }
}

@OptIn(ExperimentalHazeMaterialsApi::class)
@Composable
private fun MenuPanel(haze: HazeState, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val reduceBlur by AppSettings.reduceDynamicBlur.collectAsState()
    val shape = MaterialTheme.shapes.extraLarge
    Box(
        Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.scrim.copy(alpha = .48f))
            .clickable(interactionSource = null, indication = null, onClick = onDismiss),
        contentAlignment = Alignment.TopEnd,
    ) {
        Surface(
            color = Color.Transparent,
            contentColor = MaterialTheme.colorScheme.onSurface,
            shape = shape,
            modifier = Modifier
                .padding(top = 56.dp + captionHeight(), end = 20.dp)
                .width(IntrinsicSize.Max)
                .clip(shape)
                .then(
                    if (reduceBlur) {
                        Modifier.background(MaterialTheme.colorScheme.surface)
                    } else {
                        Modifier.optimizedHazeEffect(haze, HazeMaterials.thin(MaterialTheme.colorScheme.surface))
                    },
                )
                .clickable(interactionSource = null, indication = null, onClick = {}),
        ) {
            Column(Modifier.padding(vertical = 8.dp), content = content)
        }
    }
}

@Composable
private fun MenuRow(label: String, checked: Boolean, onClick: () -> Unit, icon: ImageVector? = null) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 20.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
        if (checked) {
            Icon(Icons.Rounded.Check, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
        } else if (icon != null) {
            Spacer(Modifier.width(16.dp))
            Icon(
                icon,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}

@Composable
private fun LibrarySort.label(): String = stringResource(
    when (this) {
        LibrarySort.DEFAULT -> R.string.sort_default
        LibrarySort.TITLE_ASC -> R.string.sort_title_ascending
        LibrarySort.TITLE_DESC -> R.string.sort_title_descending
    },
)

@Composable
private fun SongSort.label(): String = stringResource(
    when (this) {
        SongSort.DEFAULT -> R.string.sort_default
        SongSort.TRACK_NUMBER -> R.string.sort_track_number
        SongSort.TITLE_ASC -> R.string.sort_title_ascending
        SongSort.TITLE_DESC -> R.string.sort_title_descending
        SongSort.DATE_ADDED_ASC -> R.string.sort_date_added_oldest
        SongSort.DATE_ADDED_DESC -> R.string.sort_date_added
    },
)

@Composable
private fun LocalMusicSort.label(): String = stringResource(
    when (this) {
        LocalMusicSort.TITLE_ASC -> R.string.sort_title_ascending
        LocalMusicSort.TITLE_DESC -> R.string.sort_title_descending
        LocalMusicSort.DATE_ADDED -> R.string.sort_date_added
        LocalMusicSort.DATE_MODIFIED -> R.string.sort_date_modified
    },
)

private val DETAIL_TITLE_AT = 320.dp
private const val TOP_FADE_START = 0.55f
private const val TOP_FADE_RAMP = 0.3f
private const val FAR_LIST_THRESHOLD = 20
private const val SCROLL_TO_TOP_MS = 500
