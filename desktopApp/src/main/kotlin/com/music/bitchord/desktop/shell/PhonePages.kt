package com.music.bitchord.desktop.shell

import com.music.bitchord.data.matchesSearch
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.music.bitchord.R
import com.music.bitchord.data.AppleArtistPhotos
import com.music.bitchord.data.LocalGroup
import com.music.bitchord.data.LocalGroups
import com.music.bitchord.data.PlaylistSuggestions
import com.music.bitchord.data.TopPicks
import com.music.bitchord.data.YtMusicRepository
import com.music.bitchord.data.model.ArtistRef
import com.music.bitchord.data.model.BrowseType
import com.music.bitchord.data.model.DetailPage
import com.music.bitchord.data.model.HomeChip
import com.music.bitchord.data.model.HomeShelf
import com.music.bitchord.data.model.KeyedMix
import com.music.bitchord.data.model.LibraryState
import com.music.bitchord.data.model.PlaylistPrivacy
import com.music.bitchord.data.model.SPOTIFY_MISSING_PREFIX
import com.music.bitchord.data.model.SPOTIFY_PENDING_PREFIX
import com.music.bitchord.data.model.ShelfItem
import com.music.bitchord.data.model.Song
import com.music.bitchord.data.model.TopPick
import com.music.bitchord.data.model.UserPlaylist
import com.music.bitchord.data.model.withoutRepeatsOf
import com.music.bitchord.data.spotify.SPOTIFY_PAGE_PREFIX
import com.music.bitchord.data.spotify.SpotifyImporter
import com.music.bitchord.data.spotify.SpotifyLibrary
import com.music.bitchord.data.spotify.SpotifyTrack
import com.music.bitchord.data.stats.ListeningStats
import com.music.bitchord.data.stats.ReplayPeriod
import com.music.bitchord.desktop.DesktopPlaylist
import com.music.bitchord.desktop.DesktopTrackLog
import com.music.bitchord.desktop.DesktopYouTubeAuth
import com.music.bitchord.download.Downloads
import com.music.bitchord.phone.PhoneResources
import com.music.bitchord.playback.contextEntryKey
import com.music.bitchord.data.model.UiState
import com.music.bitchord.ui.navigation.AppNavigator
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import java.io.File
import java.time.LocalDateTime
import java.util.Locale

/** What [PhonePages] asks of the window: the lists only it holds. */
internal interface PhonePagesHost {
    /** Who is signed in, or null; a change of it is a change of listener. */
    fun listenerKey(): String?
    fun downloadedSongs(): List<Song>
    fun localSongs(): List<Song>
    fun localPlaylists(): List<DesktopPlaylist>
    fun saveLocalPlaylists(playlists: List<DesktopPlaylist>)
    fun homeShelves(): List<HomeShelf>

    /** Edits the Library's Playlists shelf in place, ahead of the feed catching up. */
    fun editPlaylistShelf(edit: (List<ShelfItem>) -> List<ShelfItem>)

    /** Something the Library page shows has changed; it is read again when next opened. */
    fun libraryChanged()
}

/** A playlist kept on this computer, as the page id the phone files its own local ones under. */
internal val DesktopPlaylist.browseId: String get() = LOCAL_PLAYLIST_PAGE + id

internal const val LOCAL_PLAYLIST_PAGE = "local:playlist:sp_local_"
internal const val LOCAL_DOWNLOADS_PAGE = "local:downloads"
internal const val LOCAL_MUSIC_PAGE = "local:all"

/**
 * The pages pushed over the tabs, and the feeds behind the tabs the window did not have before:
 * the phone's `MainViewModel`, as far as an album, artist, playlist, mix and history page go.
 *
 * Everything runs on [scope], which is the window's, so state is only ever touched on its thread.
 */
@Stable
internal class PhonePages(private val scope: CoroutineScope, private val host: PhonePagesHost) {

    var stack by mutableStateOf<List<DetailPage>>(emptyList())
        private set

    val navigator = AppNavigator(
        detailDepth = { stack.size },
        popDetail = ::closeDetail,
        clearDetails = { stack = emptyList() },
    )

    private val fillInJobs = HashMap<String, Job>()

    private val signedIn: Boolean get() = DesktopYouTubeAuth.isSignedIn

    // ── Pages ──

    fun openDetail(
        browseId: String,
        title: String,
        subtitle: String = "",
        thumbnailUrl: String? = null,
        type: BrowseType = BrowseType.OTHER,
    ) {
        // A double click must not push the same loading page twice.
        if (stack.lastOrNull()?.let { it.browseId == browseId && it.songs is UiState.Loading } == true) return
        val spotify = browseId.startsWith(SPOTIFY_PAGE_PREFIX)
        val resolved = if (spotify) BrowseType.PLAYLIST else browseTypeOf(browseId, type)
        stack = stack + DetailPage(
            browseId = browseId,
            title = title,
            subtitle = subtitle,
            thumbnailUrl = thumbnailUrl,
            songs = UiState.Loading,
            type = resolved,
        )
        scope.launch { if (spotify) loadSpotify(browseId) else load(browseId, title, subtitle, thumbnailUrl, resolved) }
    }

    private fun update(browseId: String, change: (DetailPage) -> DetailPage) {
        stack = stack.map { if (it.browseId == browseId) change(it) else it }
    }

    private suspend fun load(
        browseId: String,
        title: String,
        subtitle: String,
        thumbnailUrl: String?,
        type: BrowseType,
    ) {
        // A release downloaded whole goes up at once; the online listing replaces it on arrival.
        val onDevice = if (browseId.startsWith("local:")) emptyList() else downloadedCopyOf(browseId)
        if (onDevice.isNotEmpty()) {
            update(browseId) { if (it.songs is UiState.Loading) it.copy(songs = UiState.Success(onDevice)) else it }
        }
        fun waiting(page: DetailPage, next: UiState<List<Song>>) =
            page.songs is UiState.Loading || (onDevice.isNotEmpty() && next is UiState.Success)

        val local = localPageState(browseId)
        if (local != null) {
            val playlist = localPlaylist(browseId)
            val record = Downloads.recordIdOf(browseId)?.let { Downloads.collections.value[it] }
            val group = (local as? UiState.Success)?.let { LocalGroups.groupOf(browseId, it.data) }
            update(browseId) { page ->
                if (!waiting(page, local)) return@update page
                page.copy(
                    songs = local,
                    title = playlist?.title ?: page.title,
                    subtitle = when {
                        playlist != null -> text(R.string.local_playlist_subtitle, playlist.songs.size)
                        page.subtitle.isBlank() -> (record?.subtitle ?: group?.subtitle).orEmpty()
                        else -> page.subtitle
                    },
                    thumbnailUrl = playlist?.songs?.firstNotNullOfOrNull { it.thumbnailUrl }
                        ?: page.thumbnailUrl ?: record?.thumbnailUrl ?: group?.thumbnailUrl,
                )
            }
            if (playlist != null && local is UiState.Success) suggestFor(browseId)
            return
        }

        if (type == BrowseType.ARTIST) {
            YtMusicRepository.artistPage(browseId).fold(
                onSuccess = { artist ->
                    update(browseId) { page ->
                        page.copy(
                            songs = listing(artist.songs, thumbnailUrl ?: artist.thumbnailUrl),
                            sections = artist.sections,
                            // Whatever opened this from a track had only its cover and full credit.
                            thumbnailUrl = artist.thumbnailUrl ?: page.thumbnailUrl,
                            title = artist.name ?: page.title,
                            description = artist.description,
                            subscriberCountText = artist.subscriberCountText,
                            monthlyListenerCount = artist.monthlyListenerCount,
                            subscription = artist.subscription,
                        )
                    }
                },
                onFailure = { failure ->
                    update(browseId) { if (it.songs is UiState.Loading) it.copy(songs = UiState.Error(failure.friendly())) else it }
                },
            )
            return
        }

        YtMusicRepository.browseSongs(browseId).fold(
            onSuccess = { loaded ->
                loaded.owned?.let { setPlaylistOwned(browseId, it) }
                val header = loaded.header
                val artwork = thumbnailUrl ?: header?.thumbnailUrl
                val songs = listing(loaded.songs, artwork)
                update(browseId) { page ->
                    if (!waiting(page, songs)) return@update page
                    page.copy(
                        songs = songs,
                        // A card's own title is what was clicked; only a page opened bare takes the header's.
                        title = if (title.isBlank()) header?.title ?: page.title else page.title,
                        // An album's header carries the year its card often leaves off.
                        subtitle = when {
                            header == null -> page.subtitle
                            type == BrowseType.ALBUM && header.subtitle.isNotBlank() -> header.subtitle
                            subtitle.isBlank() -> header.subtitle
                            else -> page.subtitle
                        },
                        thumbnailUrl = artwork ?: page.thumbnailUrl,
                        suggestedSongs = loaded.suggested.withArtwork(artwork),
                        continuation = loaded.continuation,
                        library = loaded.library,
                        description = loaded.description,
                    )
                }
                if (loaded.songs.isEmpty()) return
                loaded.continuation?.let { fillIn(browseId, it, artwork) }
                val editable = type == BrowseType.PLAYLIST && loaded.suggested.isEmpty() &&
                    (loaded.owned ?: playlistOwned[browseId]) == true
                if (editable) {
                    fillInJobs[browseId]?.join()
                    suggestFor(browseId)
                }
            },
            onFailure = { failure ->
                update(browseId) { if (it.songs is UiState.Loading) it.copy(songs = UiState.Error(failure.friendly())) else it }
            },
        )
    }

    private fun listing(songs: List<Song>, artwork: String?): UiState<List<Song>> =
        if (songs.isEmpty()) UiState.Error(text(R.string.no_tracks_here)) else UiState.Success(songs.withArtwork(artwork))

    /** Songs to round out a playlist YouTube offered none for, off its own tracks' radio. */
    private fun suggestFor(browseId: String) {
        val page = stack.lastOrNull { it.browseId == browseId } ?: return
        if (page.suggestedSongs.isNotEmpty()) return
        val songs = (page.songs as? UiState.Success)?.data ?: return
        scope.launch {
            val picks = PlaylistSuggestions.pick(songs) { YtMusicRepository.radio(it).getOrNull() }
            if (picks.isNotEmpty()) {
                update(browseId) { if (it.suggestedSongs.isEmpty()) it.copy(suggestedSongs = picks) else it }
            }
        }
    }

    /**
     * A Spotify playlist: its rows as soon as they are read, each then swapped in place for its
     * YouTube Music match, or marked as having none.
     */
    private suspend fun loadSpotify(browseId: String) = coroutineScope {
        val playlistId = browseId.removePrefix(SPOTIFY_PAGE_PREFIX)
        launch {
            val cover = runCatching { SpotifyLibrary.cover(playlistId) }.getOrNull() ?: return@launch
            update(browseId) { it.copy(thumbnailUrl = cover) }
        }
        fun setSongs(songs: UiState<List<Song>>) = update(browseId) { it.copy(songs = songs) }
        val tracks = runCatching {
            SpotifyLibrary.tracks(playlistId) { soFar -> setSongs(UiState.Success(soFar.map { it.asPendingSong() })) }
        }.getOrElse {
            if (it is CancellationException) throw it
            setSongs(UiState.Error(it.message ?: text(R.string.failed)))
            return@coroutineScope
        }
        if (tracks.isEmpty()) {
            setSongs(UiState.Error(text(R.string.spotify_empty_tracks)))
            return@coroutineScope
        }
        val gate = Semaphore(SPOTIFY_MATCH_PARALLELISM)
        tracks.forEachIndexed { index, track ->
            launch {
                gate.withPermit {
                    if (stack.none { it.browseId == browseId }) return@withPermit
                    val match = runCatching { SpotifyImporter.matchTrack(track) }.getOrNull()
                    val found = match?.copy(thumbnailUrl = match.thumbnailUrl ?: track.imageUrl)
                        ?: track.asPendingSong().copy(videoId = SPOTIFY_MISSING_PREFIX + track.id)
                    update(browseId) { page ->
                        val list = (page.songs as? UiState.Success)?.data
                        if (list == null || index >= list.size) {
                            page
                        } else {
                            page.copy(songs = UiState.Success(list.toMutableList().also { it[index] = found }))
                        }
                    }
                }
            }
        }
    }

    /** An album, artist or folder out of a device folder, with the rows the folder already had. */
    fun openLocalGroup(group: LocalGroup) {
        if (stack.lastOrNull()?.browseId == group.browseId) return
        stack = stack + DetailPage(
            browseId = group.browseId,
            title = group.title,
            subtitle = group.subtitle,
            thumbnailUrl = group.thumbnailUrl,
            songs = listing(group.songs, null),
            type = group.type,
        )
    }

    /** Reads every open page kept on this computer again, after what is on disk has changed. */
    fun reloadLocalPages() {
        val open = stack.map { it.browseId }.filter { it.startsWith("local:") }.distinct()
        if (open.isEmpty()) return
        scope.launch {
            open.forEach { id -> localPageState(id)?.let { state -> update(id) { it.copy(songs = state) } } }
        }
    }

    private fun localPlaylist(browseId: String): DesktopPlaylist? =
        host.localPlaylists().firstOrNull { it.browseId == browseId }

    /** The one place a page kept on this computer is read; null for every other page. */
    private fun localPageState(browseId: String): UiState<List<Song>>? {
        fun nonEmpty(songs: List<Song>, empty: Int): UiState<List<Song>> =
            if (songs.isEmpty()) UiState.Error(text(empty)) else UiState.Success(songs)

        if (browseId.startsWith(LOCAL_PLAYLIST_PAGE)) {
            return nonEmpty(localPlaylist(browseId)?.songs.orEmpty(), R.string.offline_playlist_empty)
        }
        LocalGroups.folderOf(browseId)?.let { folderId ->
            val folder = (localPageState(folderId) as? UiState.Success)?.data.orEmpty()
            return nonEmpty(LocalGroups.songsOf(browseId, folder), R.string.no_tracks_here)
        }
        return when {
            Downloads.recordIdOf(browseId) != null ->
                nonEmpty(downloadedCollection(Downloads.recordIdOf(browseId)!!), R.string.downloaded_playlist_empty)
            browseId == LOCAL_DOWNLOADS_PAGE -> nonEmpty(host.downloadedSongs(), R.string.no_tracks_here)
            browseId == LOCAL_MUSIC_PAGE -> nonEmpty(host.localSongs(), R.string.no_local_audio_found)
            else -> null
        }
    }

    private fun downloadedCollection(id: String): List<Song> {
        val byId = host.downloadedSongs().associateBy { it.videoId }
        return Downloads.collections.value[id]?.videoIds.orEmpty().mapNotNull(byId::get)
    }

    /** A playlist is filed under whichever id it was downloaded from, with or without its `VL`. */
    private fun downloadedCopyOf(browseId: String): List<Song> {
        val bare = browseId.removePrefix("VL")
        val id = Downloads.collections.value.keys.firstOrNull { it.removePrefix("VL") == bare } ?: return emptyList()
        return downloadedCollection(id)
    }

    /** Follows a page's continuations in the background, growing the list under its reader. */
    private fun fillIn(browseId: String, token: String, artwork: String?) {
        fillInJobs[browseId]?.cancel()
        val job = scope.launch {
            // Lets the first page draw before the connection is spent on the second.
            delay(150)
            var next: String? = token
            while (next != null) {
                val at = next
                val fetched = retrying { YtMusicRepository.moreSongs(at).getOrNull() } ?: return@launch
                ensureActive()
                if (stack.none { it.browseId == browseId }) return@launch
                var progressed = false
                val updated = stack.map { current ->
                    if (current.browseId != browseId) return@map current
                    val existing = (current.songs as? UiState.Success)?.data ?: return@map current
                    val known = existing.mapTo(HashSet()) { it.contextEntryKey() }
                    val added = fetched.songs.filter { known.add(it.contextEntryKey()) }.withArtwork(artwork)
                    val ids = (existing + added).mapTo(HashSet()) { it.videoId }
                    val suggested = current.suggestedSongs.mapTo(HashSet()) { it.videoId }
                    val addedSuggested = fetched.suggested
                        .filter { it.videoId !in ids && suggested.add(it.videoId) }
                        .withArtwork(artwork)
                    if (added.isEmpty() && addedSuggested.isEmpty()) return@map current
                    progressed = true
                    current.copy(
                        songs = UiState.Success(existing + added),
                        suggestedSongs = current.suggestedSongs + addedSuggested,
                        continuation = fetched.continuation,
                    )
                }
                // Nothing new is the feed looping back on itself rather than running dry.
                if (!progressed) return@launch
                stack = updated
                next = fetched.continuation
            }
        }
        fillInJobs[browseId] = job
        job.invokeOnCompletion { if (fillInJobs[browseId] === job) fillInJobs.remove(browseId) }
    }

    private suspend fun <T : Any> retrying(attempt: suspend () -> T?): T? {
        attempt()?.let { return it }
        for (wait in FILL_IN_RETRIES_MS) {
            delay(wait)
            attempt()?.let { return it }
        }
        return null
    }

    /** Every track behind an album or playlist card, its later pages included. */
    suspend fun collectSongs(browseId: String, artwork: String?): Result<List<Song>> =
        when (val local = localPageState(browseId)) {
            is UiState.Success -> Result.success(local.data)
            is UiState.Error -> Result.failure(IllegalStateException(local.message))
            UiState.Loading -> Result.failure(IllegalStateException(text(R.string.no_tracks_here)))
            null -> YtMusicRepository.allSongs(browseId)
        }.map { it.withArtwork(artwork) }

    fun closeDetail(): Boolean {
        if (stack.isEmpty()) return false
        stack = stack.dropLast(1)
        navigator.onDetailStackShrunk(stack.size)
        return true
    }

    // ── Saving and following ──

    /** Whether a release shown on an artist's page, rather than on its own, is in the library. */
    val releaseLibrary = mutableStateMapOf<String, LibraryState>()

    fun loadReleaseLibrary(browseId: String) {
        if (browseId in releaseLibrary) return
        scope.launch {
            YtMusicRepository.releaseLibraryState(browseId).getOrNull()?.let { releaseLibrary[browseId] = it }
        }
    }

    fun toggleReleaseLibrary(browseId: String) {
        if (!signedIn) return
        scope.launch {
            val current = releaseLibrary[browseId]
                ?: YtMusicRepository.releaseLibraryState(browseId).getOrNull()
                ?: return@launch
            releaseLibrary[browseId] = current.copy(saved = !current.saved)
            if (YtMusicRepository.setSaved(current.playlistId, !current.saved).isSuccess) {
                host.libraryChanged()
            } else {
                releaseLibrary[browseId] = current
            }
        }
    }

    fun toggleLibrary(browseId: String) {
        if (!signedIn) return
        val current = stack.firstOrNull { it.browseId == browseId }?.library ?: return
        fun show(saved: Boolean) = update(browseId) { it.copy(library = it.library?.copy(saved = saved)) }
        show(!current.saved)
        scope.launch {
            if (YtMusicRepository.setSaved(current.playlistId, !current.saved).isSuccess) {
                host.libraryChanged()
            } else {
                show(current.saved)
            }
        }
    }

    fun toggleSubscription(browseId: String) {
        if (!signedIn) return
        val current = stack.firstOrNull { it.browseId == browseId }?.subscription ?: return
        fun show(on: Boolean) = update(browseId) { it.copy(subscription = it.subscription?.copy(subscribed = on)) }
        show(!current.subscribed)
        scope.launch {
            if (YtMusicRepository.setSubscribed(current.channelId, !current.subscribed).isSuccess) {
                host.libraryChanged()
            } else {
                show(current.subscribed)
            }
        }
    }

    // ── The account's playlists ──

    var playlists by mutableStateOf<List<UserPlaylist>>(emptyList())
        private set
    var playlistsLoading by mutableStateOf(false)
        private set

    /** Which of them the account made itself, as far as anything has said; see [resolvePlaylistOwnership]. */
    val playlistOwned = mutableStateMapOf<String, Boolean>()
    private val ownershipInFlight = HashSet<String>()

    private fun setPlaylistOwned(browseId: String, owned: Boolean) {
        playlistOwned[browseId] = owned
    }

    fun loadPlaylists() {
        if (!signedIn) return
        val identity = host.listenerKey()
        playlistsLoading = playlists.isEmpty()
        scope.launch {
            YtMusicRepository.userPlaylists().onSuccess { if (identity == host.listenerKey()) playlists = it }
            playlistsLoading = false
        }
    }

    /** Only a playlist's own page says who made it, so a card's menu has to ask. */
    fun resolvePlaylistOwnership(browseId: String?) {
        if (!signedIn || browseId == null || browseId in playlistOwned || browseId in ownershipInFlight) return
        if (playlists.none { it.browseId == browseId }) return
        ownershipInFlight += browseId
        scope.launch {
            YtMusicRepository.playlistOwned(browseId).onSuccess { if (it != null) setPlaylistOwned(browseId, it) }
            ownershipInFlight -= browseId
        }
    }

    fun editablePlaylist(browseId: String?): UserPlaylist? {
        if (!signedIn || browseId == null || playlistOwned[browseId] != true) return null
        return playlists.firstOrNull { it.browseId == browseId }
    }

    /** How a batch of additions went. */
    class Added(val added: Int, val alreadyThere: Int, val failed: Int)

    /** Adds [songs] to each playlist, one at a time, leaving out what each already holds. */
    suspend fun addToPlaylists(targets: List<UserPlaylist>, songs: List<Song>): Added {
        val distinct = songs.distinctBy { it.videoId }
        if (!signedIn) return Added(0, 0, distinct.size * targets.size)
        var added = 0
        var alreadyThere = 0
        var failed = 0
        targets.forEach { playlist ->
            val open = stack.firstOrNull { it.browseId == playlist.browseId }?.songs as? UiState.Success
            val known = (open?.data ?: YtMusicRepository.allSongs(playlist.browseId).getOrNull())
                .orEmpty().mapTo(HashSet()) { it.videoId }
            val missing = distinct.filterNot { it.videoId in known }
            alreadyThere += distinct.size - missing.size
            missing.chunked(PLAYLIST_BATCH).forEach { chunk ->
                YtMusicRepository.addToPlaylist(playlist.playlistId, chunk.map { it.videoId }).fold(
                    onSuccess = { ids ->
                        host.libraryChanged()
                        added += chunk.size
                        chunk.forEach { appendToOpenPlaylist(playlist.browseId, it, ids[it.videoId]) }
                    },
                    onFailure = { failed += chunk.size },
                )
            }
        }
        return Added(added, alreadyThere, failed)
    }

    /** Makes an account playlist holding [songs]; its page id, or null if YouTube refused. */
    suspend fun createAccountPlaylist(title: String, privacy: PlaylistPrivacy, songs: List<Song>): String? {
        if (!signedIn) return null
        val name = title.trim().ifBlank { text(R.string.new_playlist) }
        val distinct = songs.distinctBy { it.videoId }
        val playlistId = YtMusicRepository.createPlaylist(
            title = name,
            privacy = privacy,
            videoIds = distinct.take(PLAYLIST_BATCH).map { it.videoId },
        ).getOrElse {
            DesktopTrackLog.log("playlist: could not create '$name': ${it.message}")
            return null
        }
        distinct.drop(PLAYLIST_BATCH).chunked(PLAYLIST_BATCH).forEach { chunk ->
            YtMusicRepository.addToPlaylist(playlistId, chunk.map { it.videoId })
        }
        val created = UserPlaylist(
            playlistId = playlistId,
            title = name,
            subtitle = if (distinct.isEmpty()) "" else PhoneResources.plural(R.plurals.song_count_plural, distinct.size, distinct.size),
            thumbnailUrl = distinct.firstNotNullOfOrNull { it.thumbnailUrl },
        )
        setPlaylistOwned(created.browseId, true)
        host.libraryChanged()
        playlists = listOf(created) + playlists.filterNot { it.playlistId == playlistId }
        host.editPlaylistShelf { items ->
            val card = ShelfItem(
                title = created.title,
                subtitle = created.subtitle,
                thumbnailUrl = created.thumbnailUrl,
                videoId = null,
                browseId = created.browseId,
            )
            listOf(card) + items.filterNot { it.browseId == created.browseId }
        }
        return created.browseId
    }

    fun removeFromPlaylist(browseId: String, song: Song) {
        val setVideoId = song.setVideoId ?: return
        if (!signedIn) return
        scope.launch {
            YtMusicRepository.removeFromPlaylist(browseId.removePrefix("VL"), listOf(setVideoId to song.videoId))
                .onSuccess {
                    host.libraryChanged()
                    update(browseId) { page ->
                        val songs = (page.songs as? UiState.Success)?.data ?: return@update page
                        page.copy(songs = UiState.Success(songs.filterNot { it.setVideoId == setVideoId }))
                    }
                }
        }
    }

    fun addSuggestedSong(browseId: String, song: Song) {
        fun taken() = update(browseId) { page ->
            page.copy(suggestedSongs = page.suggestedSongs.filterNot { it.videoId == song.videoId })
        }
        if (localPlaylist(browseId) != null) {
            addToLocalPlaylists(setOf(browseId), listOf(song))
            taken()
            return
        }
        if (!signedIn) return
        scope.launch {
            YtMusicRepository.addToPlaylist(browseId.removePrefix("VL"), listOf(song.videoId)).onSuccess { ids ->
                host.libraryChanged()
                taken()
                appendToOpenPlaylist(browseId, song, ids[song.videoId])
            }
        }
    }

    /** Puts [song] at the end of the playlist's page if it is open, where YouTube itself puts it. */
    private fun appendToOpenPlaylist(browseId: String, song: Song, setVideoId: String?) = update(browseId) { page ->
        val songs = when (val state = page.songs) {
            is UiState.Success -> state.data
            is UiState.Error -> if (state.message == text(R.string.no_tracks_here)) emptyList() else return@update page
            UiState.Loading -> return@update page
        }
        if (songs.any { it.videoId == song.videoId }) return@update page
        val added = song.copy(setVideoId = setVideoId, thumbnailUrl = song.thumbnailUrl ?: page.thumbnailUrl)
        page.copy(songs = UiState.Success(songs + added))
    }

    fun renamePlaylist(playlist: UserPlaylist, title: String) {
        val name = title.trim()
        if (!signedIn || name.isBlank() || name == playlist.title) return
        scope.launch {
            YtMusicRepository.renamePlaylist(playlist.playlistId, name).onSuccess {
                playlists = playlists.map { if (it.playlistId == playlist.playlistId) it.copy(title = name) else it }
                host.editPlaylistShelf { items ->
                    items.map { if (it.browseId == playlist.browseId) it.copy(title = name) else it }
                }
                update(playlist.browseId) { it.copy(title = name) }
                host.libraryChanged()
            }
        }
    }

    suspend fun playlistEntries(playlist: UserPlaylist): Result<List<Song>> =
        YtMusicRepository.playlistEntries(playlist.browseId)

    suspend fun reorderPlaylist(playlist: UserPlaylist, original: List<Song>, reordered: List<Song>): Boolean {
        if (!signedIn) return false
        return YtMusicRepository.reorderPlaylist(
            playlist.playlistId,
            current = original.mapNotNull { it.setVideoId },
            target = reordered.mapNotNull { it.setVideoId },
        ).onSuccess {
            host.libraryChanged()
            update(playlist.browseId) { page ->
                if (page.songs !is UiState.Success) return@update page
                page.copy(songs = UiState.Success(reordered.withArtwork(page.thumbnailUrl)))
            }
        }.isSuccess
    }

    fun deletePlaylist(playlist: UserPlaylist) {
        if (!signedIn) return
        scope.launch {
            YtMusicRepository.deletePlaylist(playlist.playlistId).onSuccess {
                playlists = playlists.filterNot { it.playlistId == playlist.playlistId }
                host.editPlaylistShelf { items -> items.filterNot { it.browseId == playlist.browseId } }
                closePage(playlist.browseId)
                host.libraryChanged()
            }
        }
    }

    private fun closePage(browseId: String) {
        stack = stack.filterNot { it.browseId == browseId }
        navigator.onDetailStackShrunk(stack.size)
    }

    // ── Playlists kept on this computer ──

    fun createLocalPlaylist(title: String, songs: List<Song>): DesktopPlaylist {
        val playlist = DesktopPlaylist(title = title.trim().ifBlank { text(R.string.new_playlist) }, songs = songs)
        host.saveLocalPlaylists(host.localPlaylists() + playlist)
        return playlist
    }

    fun addToLocalPlaylists(browseIds: Set<String>, songs: List<Song>): Added {
        var added = 0
        var alreadyThere = 0
        host.saveLocalPlaylists(
            host.localPlaylists().map { playlist ->
                if (playlist.browseId !in browseIds) return@map playlist
                val known = playlist.songs.mapTo(HashSet()) { it.videoId }
                val missing = songs.filter { known.add(it.videoId) }
                added += missing.size
                alreadyThere += songs.size - missing.size
                playlist.copy(songs = playlist.songs + missing)
            },
        )
        reloadLocalPages()
        return Added(added, alreadyThere, 0)
    }

    fun removeFromLocalPlaylist(browseId: String, song: Song) {
        host.saveLocalPlaylists(
            host.localPlaylists().map { playlist ->
                if (playlist.browseId != browseId) playlist
                else playlist.copy(songs = playlist.songs.filterNot { it.videoId == song.videoId })
            },
        )
        reloadLocalPages()
    }

    fun renameLocalPlaylist(browseId: String, title: String) {
        val name = title.trim()
        if (name.isBlank()) return
        host.saveLocalPlaylists(
            host.localPlaylists().map { if (it.browseId == browseId) it.copy(title = name) else it },
        )
        update(browseId) { it.copy(title = name) }
    }

    fun deleteLocalPlaylist(browseId: String) {
        closePage(browseId)
        host.saveLocalPlaylists(host.localPlaylists().filterNot { it.browseId == browseId })
    }

    // ── Radio tab ──

    var mixes by mutableStateOf<UiState<List<KeyedMix>>>(UiState.Loading)
        private set
    private var mixesFor: String? = null

    /** Loads the mixes the first time the tab is shown, and again for another listener. */
    fun onMixesShown() {
        if (signedIn && mixesFor != host.listenerKey()) scope.launch { loadMixes() }
    }

    suspend fun loadMixes(keepShown: Boolean = false) {
        val identity = host.listenerKey()
        mixesFor = identity
        if (!keepShown) mixes = UiState.Loading
        val state = YtMusicRepository.mixedForYouKeyed().fold(
            onSuccess = { UiState.Success(it) },
            onFailure = { UiState.Error(it.friendly()) },
        )
        if (identity == host.listenerKey() && !(keepShown && state is UiState.Error)) mixes = state
    }

    /** What this computer keeps — downloads, its music folder — that answers [term]. */
    fun searchKept(term: String): List<Song> =
        (host.downloadedSongs() + host.localSongs()).distinctBy { it.videoId }.filter { it.matchesSearch(term) }

    // ── History ──

    var history by mutableStateOf<UiState<List<Song>>>(UiState.Loading)
        private set

    fun loadHistory() {
        if (!signedIn) {
            history = UiState.Error(text(R.string.history_sign_in_required))
            return
        }
        val identity = host.listenerKey()
        history = UiState.Loading
        scope.launch {
            val next = YtMusicRepository.history().fold(
                onSuccess = {
                    if (it.isEmpty()) UiState.Error(text(R.string.history_empty)) else UiState.Success(it)
                },
                onFailure = { UiState.Error(it.friendly()) },
            )
            if (identity == host.listenerKey()) history = next
        }
    }

    suspend fun removeFromHistory(token: String): Boolean =
        YtMusicRepository.removeFromHistory(token).onSuccess {
            (history as? UiState.Success)?.let { shown ->
                history = UiState.Success(shown.data.filterNot { it.feedbackToken == token })
            }
            YtMusicRepository.invalidateHistoryCache()
        }.isSuccess

    // ── Home's extras: the chips over it and the Top Picks row ──

    var chips by mutableStateOf<List<HomeChip>>(emptyList())
    var chip by mutableStateOf<HomeChip?>(null)
        private set
    var chipFeed by mutableStateOf<UiState<List<HomeShelf>>>(UiState.Loading)
        private set
    var chipLoadingMore by mutableStateOf(false)
        private set
    private var chipJob: Job? = null
    private var chipContinuation: String? = null
    private val chipTitles = HashSet<String>()

    fun selectChip(selected: HomeChip?) {
        chipJob?.cancel()
        chip = selected
        chipFeed = UiState.Loading
        chipContinuation = null
        chipLoadingMore = false
        chipTitles.clear()
        if (selected == null) return
        chipJob = scope.launch {
            YtMusicRepository.home(selected.params).fold(
                onSuccess = { feed ->
                    val shelves = feed.shelves.withoutRepeatsOf(emptyList())
                        .filter { chipTitles.add(it.title.lowercase(Locale.ROOT)) }
                    chipContinuation = feed.continuation.takeIf { shelves.isNotEmpty() }
                    chipFeed = UiState.Success(shelves)
                },
                onFailure = { chipFeed = UiState.Error(it.friendly()) },
            )
        }
    }

    fun loadMoreChip() {
        val token = chipContinuation ?: return
        if (chipLoadingMore) return
        chipLoadingMore = true
        chipJob = scope.launch {
            YtMusicRepository.moreHome(token).onSuccess { feed ->
                val existing = (chipFeed as? UiState.Success)?.data.orEmpty()
                val added = feed.shelves.withoutRepeatsOf(existing)
                    .filter { chipTitles.add(it.title.lowercase(Locale.ROOT)) }
                chipContinuation = feed.continuation.takeIf { added.isNotEmpty() }
                if (added.isNotEmpty()) chipFeed = UiState.Success(existing + added)
            }
            chipLoadingMore = false
        }
    }

    var topPicks by mutableStateOf<List<TopPick>?>(null)
        private set
    var topPicksLoading by mutableStateOf(false)
        private set
    private var topPicksJob: Job? = null
    private var topPicksSlot: String? = null

    /**
     * Puts the Top Picks row on screen. A row lasts one hour of the clock; the last one stays up
     * while the next is built, so Home never waits on it.
     */
    fun loadTopPicks() {
        topPicksJob?.cancel()
        val identity = host.listenerKey()
        val file = File(com.music.bitchord.phone.android.content.Context.filesDir, TOP_PICKS_FILE)
        val slot = slot()
        topPicksJob = scope.launch {
            val stored = withContext(Dispatchers.IO) {
                runCatching { file.takeIf(File::exists)?.readText() }.getOrNull()?.let(TopPicks::decode)
            }?.takeIf { it.listener == identity && it.picks.isNotEmpty() }
            stored?.let { AppleArtistPhotos.seed(it.photos) }
            topPicks = stored?.picks
            topPicksSlot = stored?.day
            if (stored?.day == slot) {
                topPicksLoading = false
                return@launch
            }
            topPicksLoading = topPicks == null
            val built = buildTopPicks(stored)
            if (identity != host.listenerKey()) return@launch
            topPicksLoading = false
            if (built == null || built.picks.isEmpty()) {
                if (topPicks == null) topPicks = emptyList()
                return@launch
            }
            topPicks = built.picks
            topPicksSlot = slot
            withContext(Dispatchers.IO) {
                runCatching {
                    file.writeText(
                        TopPicks.encode(
                            TopPicks.Stored(
                                listener = identity,
                                day = slot,
                                picks = built.picks,
                                photos = AppleArtistPhotos.snapshot(),
                                affinity = built.affinity,
                                recent = built.recent,
                            ),
                        ),
                    )
                }
            }
        }
    }

    /** As the window comes back: the next hour's row, if the clock has moved on. */
    fun refreshTopPicksIfStale() {
        if (topPicksJob?.isActive == true || topPicksSlot == null || topPicksSlot == slot()) return
        loadTopPicks()
    }

    private fun slot(now: LocalDateTime = LocalDateTime.now()) = "${now.toLocalDate()}T%02d".format(now.hour)

    private suspend fun buildTopPicks(stored: TopPicks.Stored?): TopPicks.Build? {
        // Home's first page may already hold the account's mixes; give it a moment to land.
        repeat(TOP_PICKS_HOME_CHECKS) { if (host.homeShelves().isEmpty()) delay(TOP_PICKS_HOME_CHECK_MS) }
        return try {
            TopPicks.build(
                homeShelves = host.homeShelves(),
                local = localTaste(),
                affinity = stored?.affinity.orEmpty(),
                recent = stored?.recent.orEmpty(),
            )
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            DesktopTrackLog.log("top picks failed: ${failure.message}")
            null
        }
    }

    /** This app's own chart for the month: Top Picks' second opinion, and all it has signed out. */
    private suspend fun localTaste(): TopPicks.LocalTaste {
        val month = runCatching { ListeningStats.summary(ReplayPeriod.THIS_MONTH) }.getOrNull()
            ?: return TopPicks.LocalTaste()
        return TopPicks.LocalTaste(
            artists = month.artists.take(10).map { ArtistRef(name = it.title, browseId = it.browseId) },
            songs = month.songs.take(5).map { it.song },
            genres = month.genres.take(3).map { it.title },
            artistPlays = month.artists.mapNotNull { entry -> entry.browseId?.let { it to entry.plays } }.toMap(),
        )
    }

    /** Another listener, or none: nothing above belongs to them. */
    fun onListenerChanged() {
        playlists = emptyList()
        playlistOwned.clear()
        releaseLibrary.clear()
        mixes = UiState.Loading
        mixesFor = null
        history = UiState.Loading
        selectChip(null)
        chips = emptyList()
        topPicks = null
        loadPlaylists()
        loadTopPicks()
    }

    companion object {
        private const val TOP_PICKS_FILE = "top_picks_v4.json"
        private const val TOP_PICKS_HOME_CHECKS = 32
        private const val TOP_PICKS_HOME_CHECK_MS = 250L
        private const val SPOTIFY_MATCH_PARALLELISM = 6
        private const val PLAYLIST_BATCH = 50
        private val FILL_IN_RETRIES_MS = longArrayOf(2_000L, 5_000L, 15_000L)

        /** Cards do not say what they point at; YouTube's browse ids are prefixed by kind. */
        fun browseTypeOf(browseId: String, fallback: BrowseType = BrowseType.OTHER): BrowseType = when {
            browseId.startsWith(LOCAL_PLAYLIST_PAGE) -> BrowseType.PLAYLIST
            browseId.startsWith(Downloads.PLAYLIST_PREFIX) ->
                if (Downloads.recordIdOf(browseId)?.let { Downloads.collections.value[it] }?.playlist == false) {
                    BrowseType.ALBUM
                } else {
                    BrowseType.PLAYLIST
                }
            browseId.startsWith(LocalGroups.PREFIX) -> LocalGroups.typeOf(browseId) ?: fallback
            browseId.startsWith("UC") -> BrowseType.ARTIST
            browseId.startsWith("MPREb") || browseId.startsWith("VLOLAK") || browseId.startsWith("OLAK") -> BrowseType.ALBUM
            browseId.startsWith("VL") || browseId.startsWith("PL") -> BrowseType.PLAYLIST
            else -> fallback
        }
    }
}

/** An album says its cover once, on the page; its rows arrive without one. */
internal fun List<Song>.withArtwork(fallback: String?): List<Song> =
    if (fallback == null) this else map { if (it.thumbnailUrl == null) it.copy(thumbnailUrl = fallback) else it }

private fun SpotifyTrack.asPendingSong() = Song(
    videoId = SPOTIFY_PENDING_PREFIX + id,
    title = title,
    artist = artist,
    thumbnailUrl = imageUrl,
    durationText = durationMs.takeIf { it > 0 }?.let { ms -> "%d:%02d".format(ms / 60000, ms / 1000 % 60) },
    albumName = album,
)

internal fun text(id: Int, vararg arguments: Any?): String = PhoneResources.string(id, *arguments)

internal fun Throwable.friendly(): String = when {
    message?.contains("resolve host", true) == true || this is java.net.UnknownHostException ||
        this is java.nio.channels.UnresolvedAddressException -> text(R.string.no_internet_connection)
    message?.contains("401") == true || message?.contains("403") == true -> text(R.string.youtube_request_rejected)
    else -> message ?: text(R.string.something_went_wrong)
}
