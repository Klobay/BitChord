package com.music.bitchord.desktop.shell

import dev.chrisbanes.haze.HazeState
import androidx.compose.runtime.Composable
import com.music.bitchord.data.lyrics.LyricLine
import com.music.bitchord.ui.LyricsProviderState
import com.music.bitchord.data.lyrics.LyricsSource
import com.music.bitchord.data.model.Account
import com.music.bitchord.data.model.BrowseItem
import com.music.bitchord.data.model.HomeShelf
import com.music.bitchord.data.model.LibraryPage
import com.music.bitchord.data.model.LikeStatus
import com.music.bitchord.data.model.MoodGenre
import com.music.bitchord.data.model.MoodGenreSection
import com.music.bitchord.data.model.PlaylistPrivacy
import com.music.bitchord.data.model.SearchFilter
import com.music.bitchord.data.model.SearchHistoryEntity
import com.music.bitchord.data.model.SearchResult
import com.music.bitchord.data.model.Song
import com.music.bitchord.data.model.UiState
import com.music.bitchord.desktop.DesktopPlaylist
import com.music.bitchord.desktop.DesktopQueueSource
import com.music.bitchord.desktop.DesktopUpdateChecker
import com.music.bitchord.playback.PlaybackPosition

/**
 * What the window's shell asks of the app behind it: the engine and its queue, the feeds, the
 * account. The phone's shell reads the same things off its media controller and its view model;
 * here `BitChordDesktopApp` answers for both.
 */
internal interface PhoneApp {
    // ── Playing ──
    val song: Song?
    val isPlaying: Boolean
    val isLoading: Boolean
    val durationMs: Long
    val position: PlaybackPosition
    val queue: List<Song>
    val queueIndex: Int
    val hasPrevious: Boolean
    val hasNext: Boolean
    val repeatMode: Int
    val shuffle: Boolean
    val autoplay: Boolean
    val automix: Boolean
    val inParty: Boolean

    /** A party's host has the music, and nothing here may move it. */
    val controlsLocked: Boolean

    /** Whether Previous goes back to the start of the track rather than to the one before. */
    fun previousRestarts(): Boolean
    fun togglePlayPause()
    fun next()
    fun previous()
    fun seek(positionMs: Long)
    fun setShuffle(on: Boolean)
    fun cycleRepeat()
    fun toggleAutoplay()
    fun toggleAutomix()

    fun jumpTo(index: Int)
    fun removeFromQueue(index: Int)
    fun moveInQueue(from: Int, to: Int)
    fun clearQueue()

    /** Puts the queue back the way it is now. */
    fun queueRestorer(): () -> Unit

    /** One track and whatever AutoPlay finds to follow it. */
    fun playRadio(song: Song, source: DesktopQueueSource?)

    /** [songs] from [index]; [shuffled] settles shuffle first, or leaves it as it is when null. */
    fun playSongs(songs: List<Song>, index: Int, source: DesktopQueueSource?, shuffled: Boolean? = null)

    /** A station that arrives as a list, played in the order it came. */
    fun playStation(songs: List<Song>)
    fun startRadio(song: Song)
    fun queueNext(songs: List<Song>)
    fun queueLast(songs: List<Song>)

    // ── What the listener keeps ──
    fun likeStatus(song: Song): LikeStatus
    fun toggleLike(song: Song)
    fun toggleDislike(song: Song)
    fun download(songs: List<Song>)
    val localPlaylists: List<DesktopPlaylist>
    val recentSongs: List<Song>

    // ── Feeds ──
    val home: UiState<List<HomeShelf>>
    val homeLoadingMore: Boolean
    val homeRecentsLoading: Boolean
    fun loadHome()
    fun loadMoreHome()
    val explore: UiState<List<MoodGenreSection>>
    fun loadExplore()
    val mood: MoodGenre?
    val moodShelves: UiState<List<HomeShelf>>
    fun openMood(mood: MoodGenre?)
    val library: UiState<LibraryPage>
    fun onLibraryShown()
    fun loadLibrary()

    // ── Search ──
    val query: String
    val searchFilter: SearchFilter
    val searchResults: UiState<List<SearchResult>>?
    val searchScrollReset: Int
    val searchSuggestions: List<String>
    val searchTypeahead: List<SearchResult>
    val searchHistory: List<SearchHistoryEntity>
    fun editQuery(text: String)
    fun setSearchFilter(filter: SearchFilter)
    fun submitSearch()
    fun searchFor(term: String)
    fun recordSearch(song: Song)
    fun recordSearch(item: BrowseItem)
    fun removeSearch(id: String)
    fun clearSearchHistory()

    // ── Account ──
    val signedIn: Boolean
    val account: Account?
    val spotifyConnected: Boolean
    val update: DesktopUpdateChecker.UpdateInfo?
    fun signIn()
    suspend fun importSpotifyPlaylist(title: String, privacy: PlaylistPrivacy, songs: List<Song>): String?

    // ── Lyrics ──
    val lyrics: List<LyricLine>?
    val lyricsSource: LyricsSource?
    val lyricsProviders: Map<LyricsSource, LyricsProviderState>
    val lyricsUnavailable: Boolean
    fun selectLyricsProvider(source: LyricsSource)

    /** The version of the playing track the player's menu can swap to, when there is one. */
    val canRevertToOriginal: Boolean
    val canUpgradeQuality: Boolean
    fun revertToOriginal()
    fun upgradeQuality()

    /** The settings pages, which are the window's own state behind the phone's rows. */
    val settings: PhoneSettingsHost

    /** The window's own prompts — signing in, an import, a token — over everything else. */
    @Composable
    fun Dialogs(shell: PhoneShell, haze: HazeState)
}
