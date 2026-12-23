@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.data.settings

import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import com.music.bitchord.data.model.HomeLayout
import com.music.bitchord.data.lyrics.LyricsSource
import com.music.bitchord.desktop.lyricsSourceNamed
import com.music.bitchord.data.scrobbling.ResonanceManager
import com.music.bitchord.desktop.DesktopAddonSettings
import com.music.bitchord.desktop.DesktopAddonSource
import com.music.bitchord.desktop.DesktopAudioQuality
import com.music.bitchord.desktop.DesktopDiscordRpc
import com.music.bitchord.desktop.DesktopLocalMusic
import com.music.bitchord.desktop.KEY_DONT_REPEAT_SUGGESTIONS
import com.music.bitchord.desktop.DesktopDiscordSettings
import com.music.bitchord.desktop.DesktopEqualizerMode
import com.music.bitchord.desktop.DesktopEqualizerSettings
import com.music.bitchord.desktop.DesktopLyricsClient
import com.music.bitchord.desktop.DesktopPersistence
import com.music.bitchord.desktop.DesktopScrobbleSettings
import com.music.bitchord.desktop.DesktopSpotifyToken
import com.music.bitchord.desktop.DesktopTranslationSetting
import com.music.bitchord.playback.EqualizerPreset
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.serialization.json.Json

/*
 * The phone's settings, under the phone's names, kept in this app's own store.
 *
 * Only the ones a desktop has a use for. The defaults are the phone's, so a fresh install of the
 * two looks and behaves the same.
 */

/** The tone pad, or seven sliders and a preset list. */
typealias EqualizerMode = DesktopEqualizerMode

enum class ThemeMode { SYSTEM, LIGHT, DARK }

enum class OutputPcmMode(val label: String) {
    PCM_16("16-bit PCM"),
    FLOAT_32("32-bit float"),
}

/** What to keep when a track is saved: priced per track, since it is paid for once. */
enum class DownloadQuality(val detail: String, val perTrack: String) {
    STANDARD("~128 kbps Opus · fits more on the device", "~4 MB"),
    HIGH("Best audio on offer; source quality first", "~8 MB"),
    LOSSLESS("Bit-exact if a source has it, best Opus if not", "~35 MB"),
}

/** See the phone's `AppFont`: [LEGACY] is the heavier cut the app first shipped with. */
enum class AppFont { DEFAULT, LEGACY }

/** Ordering for an on-device music library. */
enum class LocalMusicSort { TITLE_ASC, TITLE_DESC, DATE_ADDED, DATE_MODIFIED }

/** Ordering for the track list on an album or playlist page. */
enum class SongSort { DEFAULT, TRACK_NUMBER, TITLE_ASC, TITLE_DESC, DATE_ADDED_ASC, DATE_ADDED_DESC }

object AppSettings {
    private val store = DesktopPersistence()
    private val json = Json { ignoreUnknownKeys = true }

    /** A switch, saved as it is flipped. */
    class Flag internal constructor(private val key: String, private val default: Boolean) {
        internal val flow = MutableStateFlow(store.boolean(key, default))

        internal fun set(value: Boolean) {
            store.saveBoolean(key, value)
            flow.value = value
        }
    }

    private inline fun <reified T : Enum<T>> choice(key: String, default: T) = MutableStateFlow(
        enumValues<T>().firstOrNull { it.name == store.string(key, default.name) } ?: default,
    )

    private fun <T : Enum<T>> MutableStateFlow<T>.save(key: String, value: T) {
        store.saveString(key, value.name)
        this.value = value
    }

    // ── Appearance ──
    val themeMode = choice("theme_mode", ThemeMode.DARK)
    fun setThemeMode(value: ThemeMode) = themeMode.save("theme_mode", value)

    val appFont = choice("app_font", AppFont.DEFAULT)
    fun setAppFont(value: AppFont) = appFont.save("app_font", value)

    private val liquidGlassFlag = Flag("liquid_glass", false)
    val liquidGlass = liquidGlassFlag.flow
    fun setLiquidGlass(value: Boolean) = liquidGlassFlag.set(value)

    private val glassPerformanceFlag = Flag("glass_performance", false)
    val glassPerformance = glassPerformanceFlag.flow
    fun setGlassPerformance(value: Boolean) = glassPerformanceFlag.set(value)

    private val progressiveBlurFlag = Flag("progressive_blur", false)
    val progressiveBlur = progressiveBlurFlag.flow
    fun setProgressiveBlur(value: Boolean) = progressiveBlurFlag.set(value)

    private val reduceDynamicBlurFlag = Flag("reduce_dynamic_blur", false)
    val reduceDynamicBlur = reduceDynamicBlurFlag.flow
    fun setReduceDynamicBlur(value: Boolean) = reduceDynamicBlurFlag.set(value)

    private val reduceAnimationFlag = Flag("reduce_animation", false)
    val reduceAnimation = reduceAnimationFlag.flow
    fun setReduceAnimation(value: Boolean) = reduceAnimationFlag.set(value)

    private val disableBlendEffectsFlag = Flag("disable_blend_effects", false)
    val disableBlendEffects = disableBlendEffectsFlag.flow
    fun setDisableBlendEffects(value: Boolean) = disableBlendEffectsFlag.set(value)

    // ── Player ──
    val playerTheme = choice("player_theme", PlayerTheme.DEFAULT)
    fun setPlayerTheme(value: PlayerTheme) = playerTheme.save("player_theme", value)

    // A key of its own: this app once kept the setting under the phone's name with the opposite
    // default, and what it saved then was the default rather than anyone's choice.
    private val fullBleedArtworkFlag = Flag("player_full_bleed_artwork", true)
    val fullBleedArtwork = fullBleedArtworkFlag.flow
    fun setFullBleedArtwork(value: Boolean) = fullBleedArtworkFlag.set(value)

    private val portraitCoverArtFlag = Flag("portrait_cover_art", false)
    val portraitCoverArt = portraitCoverArtFlag.flow
    fun setPortraitCoverArt(value: Boolean) = portraitCoverArtFlag.set(value)

    private val fullBleedDetailArtworkFlag = Flag("full_bleed_detail_artwork", false)
    val fullBleedDetailArtwork = fullBleedDetailArtworkFlag.flow
    fun setFullBleedDetailArtwork(value: Boolean) = fullBleedDetailArtworkFlag.set(value)

    private val showTotalDurationFlag = Flag("show_total_duration", false)
    val showTotalDuration = showTotalDurationFlag.flow
    fun setShowTotalDuration(value: Boolean) = showTotalDurationFlag.set(value)

    private val hideVolumeBarFlag = Flag("hide_volume_bar", false)
    val hideVolumeBar = hideVolumeBarFlag.flow
    fun setHideVolumeBar(value: Boolean) = hideVolumeBarFlag.set(value)

    private val hidePlayerHandleFlag = Flag("hide_player_handle", false)
    val hidePlayerHandle = hidePlayerHandleFlag.flow
    fun setHidePlayerHandle(value: Boolean) = hidePlayerHandleFlag.set(value)

    private val hideSongStatusFlag = Flag("hide_song_status", false)
    val hideSongStatus = hideSongStatusFlag.flow
    fun setHideSongStatus(value: Boolean) = hideSongStatusFlag.set(value)

    private val hideLyricsPreviewFlag = Flag("hide_lyrics_preview", false)
    val hideLyricsPreview = hideLyricsPreviewFlag.flow
    fun setHideLyricsPreview(value: Boolean) = hideLyricsPreviewFlag.set(value)

    private val showQueueHistoryFlag = Flag("show_queue_history", false)
    val showQueueHistory = showQueueHistoryFlag.flow
    fun setShowQueueHistory(value: Boolean) = showQueueHistoryFlag.set(value)

    private val showBestPartFlag = Flag("show_best_part", true)
    val showBestPart = showBestPartFlag.flow
    fun setShowBestPart(value: Boolean) = showBestPartFlag.set(value)

    private val showListenTogetherButtonFlag = Flag("show_listen_together_button", false)
    val showListenTogetherButton = showListenTogetherButtonFlag.flow
    fun setShowListenTogetherButton(value: Boolean) = showListenTogetherButtonFlag.set(value)

    // ── Animated artwork ──
    private val animatedCanvasFlag = Flag("animated_canvas", true)
    val animatedCanvas = animatedCanvasFlag.flow
    fun setAnimatedCanvas(value: Boolean) = animatedCanvasFlag.set(value)

    private val disableArtistVideoFlag = Flag("disable_artist_video", false)
    val disableArtistVideo = disableArtistVideoFlag.flow
    fun setDisableArtistVideo(value: Boolean) = disableArtistVideoFlag.set(value)

    private val disableSpotifyCanvasFlag = Flag("disable_spotify_canvas", false)
    val disableSpotifyCanvas = disableSpotifyCanvasFlag.flow
    fun setDisableSpotifyCanvas(value: Boolean) = disableSpotifyCanvasFlag.set(value)

    /** The phone can ask Spotify before Apple; this app always asks it last. */
    val effectivePrioritizeSpotifyCanvas = MutableStateFlow(false)

    // ── Playback ──
    /** What a stream may cost; the phone keeps one of these for Wi-Fi and one for mobile data. */
    val audioQualityWifi = MutableStateFlow(AudioQuality.valueOf(store.audioQuality().name))
    fun setAudioQualityWifi(value: AudioQuality) {
        store.saveAudioQuality(DesktopAudioQuality.valueOf(value.name))
        audioQualityWifi.value = value
    }

    val downloadQuality = choice("download_quality", DownloadQuality.LOSSLESS)
    fun setDownloadQuality(value: DownloadQuality) = downloadQuality.save("download_quality", value)

    private val smartFadeFlag = Flag("automix", false)
    val smartFadeEnabled = smartFadeFlag.flow
    fun setSmartFadeEnabled(value: Boolean) = smartFadeFlag.set(value)

    /** A manual skip blends into the next track instead of cutting to it. */
    private val automixOnSkipFlag = Flag("automix_on_skip", false)
    val automixOnSkip = automixOnSkipFlag.flow
    fun setAutomixOnSkip(value: Boolean) = automixOnSkipFlag.set(value)

    val automixPerformanceMode = choice("automix_performance", AutomixPerformanceMode.BALANCED)
    fun setAutomixPerformanceMode(value: AutomixPerformanceMode) =
        automixPerformanceMode.save("automix_performance", value)

    val crossfadeSeconds = MutableStateFlow(store.string("crossfade_seconds", "0").toIntOrNull()?.coerceIn(0, 12) ?: 0)
    fun setCrossfadeSeconds(value: Int) {
        store.saveString("crossfade_seconds", value.coerceIn(0, 12).toString())
        crossfadeSeconds.value = value.coerceIn(0, 12)
    }

    val playbackSpeed = MutableStateFlow(store.string("playback_speed", "1.0").toFloatOrNull()?.coerceIn(0.25f, 3f) ?: 1f)
    fun setPlaybackSpeed(value: Float) {
        store.saveString("playback_speed", value.coerceIn(0.25f, 3f).toString())
        playbackSpeed.value = value.coerceIn(0.25f, 3f)
    }

    private val skipSilenceFlag = Flag("skip_silence", false)
    val skipSilence = skipSilenceFlag.flow
    fun setSkipSilence(value: Boolean) = skipSilenceFlag.set(value)

    private val spatialAudioFlag = Flag("spatial_audio", false)
    val spatialAudio = spatialAudioFlag.flow
    fun setSpatialAudio(value: Boolean) = spatialAudioFlag.set(value)

    private val dolbyAtmosFlag = Flag("dolby_atmos", true)
    val dolbyAtmos = dolbyAtmosFlag.flow
    fun setDolbyAtmos(value: Boolean) {
        dolbyAtmosFlag.set(value)
        DesktopAddonSettings.dolbyAtmosEnabled = value
        DesktopAddonSource.clearCompletedTrackCalls()
    }

    val outputPcmMode = choice("output_precision", OutputPcmMode.PCM_16)
    fun setOutputPcmMode(value: OutputPcmMode) = outputPcmMode.save("output_precision", value)

    private val dontRepeatSuggestionsFlag = Flag(KEY_DONT_REPEAT_SUGGESTIONS, false)
    val dontRepeatSuggestions = dontRepeatSuggestionsFlag.flow
    fun setDontRepeatSuggestions(value: Boolean) = dontRepeatSuggestionsFlag.set(value)

    private val showNerdStatsFlag = Flag("show_nerd_stats", false)
    val showNerdStats = showNerdStatsFlag.flow
    fun setShowNerdStats(value: Boolean) = showNerdStatsFlag.set(value)

    // ── Music on this computer ──
    private val filterNonMusicAudioFlag = Flag(DesktopLocalMusic.KEY_FILTER_NON_MUSIC_AUDIO, false)
    val filterNonMusicAudio = filterNonMusicAudioFlag.flow
    fun setFilterNonMusicAudio(value: Boolean) = filterNonMusicAudioFlag.set(value)

    /** The one folder to look in, or blank for all of them. */
    val localMusicFolderUri = MutableStateFlow(DesktopLocalMusic.folder()?.toString().orEmpty())
    fun setLocalMusicFolderUri(value: String) {
        DesktopLocalMusic.setFolder(value.takeIf(String::isNotBlank)?.let(java.nio.file.Paths::get))
        localMusicFolderUri.value = value
    }

    // ── The tray ──
    private val trayIconFlag = Flag("tray_icon", true)
    val trayIcon = trayIconFlag.flow
    fun setTrayIcon(value: Boolean) = trayIconFlag.set(value)

    private val closeToTrayFlag = Flag("close_to_tray", true)
    val closeToTray = closeToTrayFlag.flow
    fun setCloseToTray(value: Boolean) = closeToTrayFlag.set(value)

    private val sleepTimerFadeOutFlag = Flag("sleep_timer_fade_out", true)
    val sleepTimerFadeOut = sleepTimerFadeOutFlag.flow
    fun setSleepTimerFadeOut(value: Boolean) = sleepTimerFadeOutFlag.set(value)

    // ── Library links ──
    // The phone's Library also lists its song cache, a WebDAV folder and a network share, none of
    // which this app has; left blank, their rows stay off the page.
    val showCacheFolder = MutableStateFlow(false)
    val webdavUrl = MutableStateFlow("")
    val smbHost = MutableStateFlow("")
    val smbShare = MutableStateFlow("")

    /** Whether Spotify is connected; the cookie itself is [DesktopSpotifyToken]'s. */
    val spotifySpdcToken = MutableStateFlow(DesktopSpotifyToken.cookie())
    fun setSpotifySpdcToken(value: String) {
        DesktopSpotifyToken.setCookie(value)
        spotifySpdcToken.value = value.trim()
    }

    private val youtubePremiumAudioFlag = Flag("youtube_premium_audio", false)
    val youtubePremiumAudio = youtubePremiumAudioFlag.flow
    fun setYoutubePremiumAudio(value: Boolean) = youtubePremiumAudioFlag.set(value)

    // ── Home and lists ──
    private val hideRecentsFlag = Flag("hide_recents", false)
    val hideRecents = hideRecentsFlag.flow
    fun setHideRecents(value: Boolean) = hideRecentsFlag.set(value)

    private val hideTopPicksFlag = Flag("hide_top_picks", false)
    val hideTopPicks = hideTopPicksFlag.flow
    fun setHideTopPicks(value: Boolean) = hideTopPicksFlag.set(value)

    private val hideHomeVideosFlag = Flag("hide_home_videos", false)
    val hideHomeVideos = hideHomeVideosFlag.flow
    fun setHideHomeVideos(value: Boolean) = hideHomeVideosFlag.set(value)

    private val hideHomeChipsFlag = Flag("hide_home_chips", false)
    val hideHomeChips = hideHomeChipsFlag.flow
    fun setHideHomeChips(value: Boolean) = hideHomeChipsFlag.set(value)

    private val hideHomeMoodsFlag = Flag("hide_home_moods", false)
    val hideHomeMoods = hideHomeMoodsFlag.flow
    fun setHideHomeMoods(value: Boolean) = hideHomeMoodsFlag.set(value)

    private val homeSpeedDialFlag = Flag("home_speed_dial", false)
    val homeSpeedDial = homeSpeedDialFlag.flow
    fun setHomeSpeedDial(value: Boolean) = homeSpeedDialFlag.set(value)

    private val swipeToPlayNextFlag = Flag("swipe_play_next", false)
    val swipeToPlayNext = swipeToPlayNextFlag.flow
    fun setSwipeToPlayNext(value: Boolean) = swipeToPlayNextFlag.set(value)

    val homeLayout = MutableStateFlow(
        runCatching { json.decodeFromString(HomeLayout.serializer(), store.string("home_layout", "")) }
            .getOrDefault(HomeLayout.Default),
    )

    fun resetHomeLayout() = setHomeLayout(HomeLayout.Default)

    fun setHomeLayout(value: HomeLayout) {
        store.saveString("home_layout", json.encodeToString(HomeLayout.serializer(), value))
        homeLayout.value = value
    }

    val songSort = choice("song_sort", SongSort.DEFAULT)
    fun setSongSort(value: SongSort) = songSort.save("song_sort", value)

    val localMusicSort = choice("local_music_sort", LocalMusicSort.TITLE_ASC)
    fun setLocalMusicSort(value: LocalMusicSort) = localMusicSort.save("local_music_sort", value)

    val downloadsSort = choice("downloads_sort", LocalMusicSort.DATE_ADDED)
    fun setDownloadsSort(value: LocalMusicSort) = downloadsSort.save("downloads_sort", value)

    val librarySort = choice("library_sort", LibrarySort.DEFAULT)
    fun setLibrarySort(value: LibrarySort) = librarySort.save("library_sort", value)

    val localMusicViewType = choice("local_music_view_type", LibraryViewType.LIST)
    fun setLocalMusicViewType(value: LibraryViewType) = localMusicViewType.save("local_music_view_type", value)

    val downloadedMusicViewType = choice("downloaded_music_view_type", LibraryViewType.LIST)
    fun setDownloadedMusicViewType(value: LibraryViewType) =
        downloadedMusicViewType.save("downloaded_music_view_type", value)

    private val songSorts = MapSerializer(String.serializer(), String.serializer())

    /** The order each album or playlist was last left in, by its page. */
    val detailSongSorts = MutableStateFlow(
        runCatching { json.decodeFromString(songSorts, store.string("detail_song_sorts", "{}")) }
            .getOrDefault(emptyMap())
            .mapNotNull { (id, name) -> SongSort.entries.firstOrNull { it.name == name }?.let { id to it } }
            .toMap(),
    )

    fun setDetailSongSort(browseId: String, value: SongSort) {
        // The oldest go first: nobody misses the order of a page last opened two hundred pages ago.
        val next = (detailSongSorts.value - browseId + (browseId to value)).entries.toList().takeLast(200)
            .associate { it.key to it.value }
        store.saveString("detail_song_sorts", json.encodeToString(songSorts, next.mapValues { it.value.name }))
        detailSongSorts.value = next
    }

    val pinnedPlaylists = MutableStateFlow(
        store.string("pinned_playlists", "").split('\n').filter(String::isNotBlank),
    )

    /** How many playlists can be pinned at once. */
    const val MAX_PINNED_PLAYLISTS = 5

    /** Pins or unpins, answering whether it is pinned now; a pin past the limit is refused. */
    fun togglePinnedPlaylist(browseId: String): Boolean {
        val current = pinnedPlaylists.value
        val next = when {
            browseId in current -> current - browseId
            current.size >= MAX_PINNED_PLAYLISTS -> return false
            else -> current + browseId
        }
        store.saveString("pinned_playlists", next.joinToString("\n"))
        pinnedPlaylists.value = next
        return browseId in next
    }

    // ── Replay ──
    private val replayGenresFlag = Flag("replay_genres", true)
    val replayGenres = replayGenresFlag.flow
    fun setReplayGenres(value: Boolean) = replayGenresFlag.set(value)

    // ── Artist signatures, from an API the user hosts ──
    private val signatureApiEnabledFlag = Flag("signature_api_enabled", false)
    val signatureApiEnabled = signatureApiEnabledFlag.flow
    fun setSignatureApiEnabled(value: Boolean) = signatureApiEnabledFlag.set(value)

    val signatureApiUrl = MutableStateFlow(store.string("signature_api_url", ""))
    fun setSignatureApiUrl(value: String) {
        store.saveString("signature_api_url", value)
        signatureApiUrl.value = value
    }

    fun normalizeSignatureApiUrl(raw: String): String = raw.trim().trimEnd('/').take(500)

    // ── Lyrics ──
    private val syncedLyricsFlag = Flag(DesktopLyricsClient.KEY_SYNCED_LYRICS, true)
    val syncedLyrics = syncedLyricsFlag.flow
    fun setSyncedLyrics(value: Boolean) = syncedLyricsFlag.set(value)

    private val lyricsBlurFlag = Flag(DesktopLyricsClient.KEY_LYRICS_BLUR, true)
    val lyricsBlur = lyricsBlurFlag.flow
    fun setLyricsBlur(value: Boolean) = lyricsBlurFlag.set(value)

    val lyricsSourceOrder = MutableStateFlow(readLyricsOrder())
    val lyricsSources = MutableStateFlow(readLyricsSources())
    private val prioritizeSyllableSyncFlag = Flag(DesktopLyricsClient.KEY_PRIORITIZE_SYLLABLES, false)
    val prioritizeSyllableSync = prioritizeSyllableSyncFlag.flow
    fun setPrioritizeSyllableSync(value: Boolean) = prioritizeSyllableSyncFlag.set(value)

    fun setLyricsSourceOrder(value: List<LyricsSource>) {
        store.saveLyricsSourceOrder(value.map { it.label })
        lyricsSourceOrder.value = readLyricsOrder()
    }

    fun setLyricsSources(value: Set<LyricsSource>) {
        store.saveLyricsEnabledSources(value.map { it.label }.toSet())
        lyricsSources.value = value
    }

    fun resetLyricsSourceSettings() {
        val everything = DesktopLyricsClient.sources.map { it.name }
        store.saveLyricsSourceOrder(everything)
        store.saveLyricsEnabledSources(everything.toSet())
        lyricsSourceOrder.value = readLyricsOrder()
        lyricsSources.value = readLyricsSources()
        setPrioritizeSyllableSync(false)
    }

    private fun readLyricsOrder() = store.lyricsSourceOrder().mapNotNull(::lyricsSourceNamed)

    private fun readLyricsSources() = store.lyricsEnabledSources().mapNotNull(::lyricsSourceNamed).toSet()

    /** Blank while it follows the app's own language. */
    val translationLanguage: StateFlow<String> get() = DesktopTranslationSetting.language
    fun setTranslationLanguage(value: String) = DesktopTranslationSetting.set(value)

    // ── Equalizer ──
    val audioSessionId = MutableStateFlow(0)
    val equalizerEnabled: StateFlow<Boolean> get() = DesktopEqualizerSettings.enabled
    val equalizerMode: StateFlow<EqualizerMode> get() = DesktopEqualizerSettings.mode
    val equalizerToneX: StateFlow<Int> get() = DesktopEqualizerSettings.toneX
    val equalizerToneY: StateFlow<Int> get() = DesktopEqualizerSettings.toneY
    val equalizerFocused: StateFlow<Boolean> get() = DesktopEqualizerSettings.focused
    val equalizerBalance: StateFlow<Float> get() = DesktopEqualizerSettings.balance
    val equalizerBands: StateFlow<List<Float>> get() = DesktopEqualizerSettings.bands
    val equalizerPreset: StateFlow<EqualizerPreset> get() = DesktopEqualizerSettings.preset
    fun setEqualizerEnabled(value: Boolean) = DesktopEqualizerSettings.setEnabled(value)
    fun setEqualizerMode(value: EqualizerMode) = DesktopEqualizerSettings.setMode(value)
    fun setEqualizerTone(x: Int, y: Int) = DesktopEqualizerSettings.setTone(x, y)
    fun setEqualizerFocused(value: Boolean) = DesktopEqualizerSettings.setFocused(value)
    fun setEqualizerBalance(value: Float) = DesktopEqualizerSettings.setBalance(value)
    fun setEqualizerBands(value: List<Float>) = DesktopEqualizerSettings.setBands(value)
    fun setEqualizerPreset(value: EqualizerPreset) = DesktopEqualizerSettings.setPreset(value)

    // ── Scrobbling ──
    const val scrobblingAvailable = true
    val lastfmEnabled: StateFlow<Boolean> get() = DesktopScrobbleSettings.lastfmEnabled
    val lastfmUsername: StateFlow<String> get() = DesktopScrobbleSettings.lastfmUsername
    val lastfmSessionKey: StateFlow<String> get() = DesktopScrobbleSettings.lastfmSessionKey
    val lastfmScrobbleEnabled: StateFlow<Boolean> get() = DesktopScrobbleSettings.lastfmScrobble
    val lastfmNowPlaying: StateFlow<Boolean> get() = DesktopScrobbleSettings.lastfmNowPlaying
    val lastfmPrimaryArtistOnly: StateFlow<Boolean> get() = DesktopScrobbleSettings.lastfmPrimaryArtistOnly
    val scrobbleMinDuration: StateFlow<Int> get() = DesktopScrobbleSettings.minDuration
    val scrobbleDelayPercent: StateFlow<Float> get() = DesktopScrobbleSettings.delayPercent
    val scrobbleDelaySeconds: StateFlow<Int> get() = DesktopScrobbleSettings.delaySeconds
    val listenBrainzEnabled: StateFlow<Boolean> get() = DesktopScrobbleSettings.listenBrainzEnabled
    val listenBrainzToken: StateFlow<String> get() = DesktopScrobbleSettings.listenBrainzToken
    val listenBrainzPrimaryArtistOnly: StateFlow<Boolean>
        get() = DesktopScrobbleSettings.listenBrainzPrimaryArtistOnly

    fun setLastfmEnabled(value: Boolean) = DesktopScrobbleSettings.setLastfmEnabled(value)
    fun setLastfmScrobbleEnabled(value: Boolean) = DesktopScrobbleSettings.setLastfmScrobble(value)
    fun setLastfmNowPlaying(value: Boolean) = DesktopScrobbleSettings.setLastfmNowPlaying(value)
    fun setLastfmPrimaryArtistOnly(value: Boolean) = DesktopScrobbleSettings.setLastfmPrimaryArtistOnly(value)

    /** The phone clears a session by saving blanks one at a time; here they go together. */
    fun setLastfmSessionKey(value: String) {
        if (value.isBlank()) DesktopScrobbleSettings.signOutOfLastfm()
    }

    fun setLastfmUsername(value: String) {
        if (value.isBlank()) DesktopScrobbleSettings.signOutOfLastfm()
    }

    fun setScrobbleMinDuration(value: Int) = DesktopScrobbleSettings.setMinDuration(value)
    fun setScrobbleDelayPercent(value: Float) = DesktopScrobbleSettings.setDelayPercent(value)
    fun setScrobbleDelaySeconds(value: Int) = DesktopScrobbleSettings.setDelaySeconds(value)
    fun setListenBrainzEnabled(value: Boolean) = DesktopScrobbleSettings.setListenBrainzEnabled(value)
    fun setListenBrainzToken(value: String) = DesktopScrobbleSettings.setListenBrainzToken(value)
    fun setListenBrainzPrimaryArtistOnly(value: Boolean) =
        DesktopScrobbleSettings.setListenBrainzPrimaryArtistOnly(value)

    private val resonanceEnabledFlag = Flag("resonance_enabled", false)
    val resonanceEnabled = resonanceEnabledFlag.flow
    fun setResonanceEnabled(value: Boolean) = resonanceEnabledFlag.set(value)

    val resonanceServer = MutableStateFlow(store.string("resonance_server", ""))
    fun setResonanceServer(value: String) {
        val normalized = ResonanceManager.normalizeServer(value)
        store.saveString("resonance_server", normalized)
        resonanceServer.value = normalized
    }

    val resonanceUsername = MutableStateFlow(store.string("resonance_username", ""))
    fun setResonanceUsername(value: String) {
        store.saveString("resonance_username", value.trim())
        resonanceUsername.value = value.trim()
    }

    val resonanceApiKey = MutableStateFlow(store.string("resonance_api_key", ""))
    fun setResonanceApiKey(value: String) {
        store.saveString("resonance_api_key", value.trim())
        resonanceApiKey.value = value.trim()
    }

    private val resonancePrimaryArtistOnlyFlag = Flag("resonance_primary_artist_only", false)
    val resonancePrimaryArtistOnly = resonancePrimaryArtistOnlyFlag.flow
    fun setResonancePrimaryArtistOnly(value: Boolean) = resonancePrimaryArtistOnlyFlag.set(value)

    val resonanceThresholdPercent = MutableStateFlow(store.int("resonance_threshold_percent", 45).coerceIn(10, 100))
    fun setResonanceThresholdPercent(value: Int) {
        store.saveInt("resonance_threshold_percent", value.coerceIn(10, 100))
        resonanceThresholdPercent.value = value.coerceIn(10, 100)
    }

    fun clearResonance() {
        setResonanceEnabled(false)
        setResonanceServer("")
        setResonanceUsername("")
        setResonanceApiKey("")
    }

    // ── Discord ──
    // Discord running on this computer signs the card itself, so it counts as connected with no token.
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    val discordToken: StateFlow<String> =
        combine(DesktopDiscordRpc.token, DesktopDiscordRpc.localClient) { token, local ->
            token.ifEmpty { if (local) DISCORD_ON_THIS_COMPUTER else "" }
        }.stateIn(scope, SharingStarted.Eagerly, DesktopDiscordRpc.token.value)
    private const val DISCORD_ON_THIS_COMPUTER = "this-computer"

    fun setDiscordToken(value: String) = DesktopDiscordRpc.keepToken(value)

    val discordUsername = MutableStateFlow(store.string("discord_handle", ""))
    val discordName: StateFlow<String> get() = DesktopDiscordRpc.username
    val discordAvatar = MutableStateFlow(store.string("discord_avatar", ""))
    fun setDiscordAccount(username: String, name: String, avatar: String?) {
        store.saveString("discord_handle", username)
        store.saveString("discord_avatar", avatar.orEmpty())
        discordUsername.value = username
        discordAvatar.value = avatar.orEmpty()
        DesktopDiscordRpc.keepUser(name)
    }

    fun clearDiscordAccount() {
        DesktopDiscordRpc.signOut()
        setDiscordAccount("", "", null)
    }

    val discordRpcEnabled: StateFlow<Boolean> get() = DesktopDiscordRpc.enabled
    val discordUseDetails: StateFlow<Boolean> get() = DesktopDiscordSettings.useDetails
    val discordShowAudioQuality: StateFlow<Boolean> get() = DesktopDiscordSettings.showAudioQuality
    val discordAdvancedMode: StateFlow<Boolean> get() = DesktopDiscordSettings.advancedMode
    val discordStatus: StateFlow<String> get() = DesktopDiscordSettings.status
    val discordActivityType: StateFlow<String> get() = DesktopDiscordSettings.activityType
    val discordActivityName: StateFlow<String> get() = DesktopDiscordSettings.activityName
    val discordButton1Text: StateFlow<String> get() = DesktopDiscordSettings.button1Text
    val discordButton1Visible: StateFlow<Boolean> get() = DesktopDiscordSettings.button1Visible
    val discordButton2Text: StateFlow<String> get() = DesktopDiscordSettings.button2Text
    val discordButton2Visible: StateFlow<Boolean> get() = DesktopDiscordSettings.button2Visible
    fun setDiscordRpcEnabled(value: Boolean) = DesktopDiscordRpc.setEnabled(value)
    fun setDiscordUseDetails(value: Boolean) = DesktopDiscordSettings.setUseDetails(value)
    fun setDiscordShowAudioQuality(value: Boolean) = DesktopDiscordSettings.setShowAudioQuality(value)
    fun setDiscordAdvancedMode(value: Boolean) = DesktopDiscordSettings.setAdvancedMode(value)
    fun setDiscordStatus(value: String) = DesktopDiscordSettings.setStatus(value)
    fun setDiscordActivityType(value: String) = DesktopDiscordSettings.setActivityType(value)
    fun setDiscordActivityName(value: String) = DesktopDiscordSettings.setActivityName(value)
    fun setDiscordButton1Text(value: String) = DesktopDiscordSettings.setButton1Text(value)
    fun setDiscordButton1Visible(value: Boolean) = DesktopDiscordSettings.setButton1Visible(value)
    fun setDiscordButton2Text(value: String) = DesktopDiscordSettings.setButton2Text(value)
    fun setDiscordButton2Visible(value: Boolean) = DesktopDiscordSettings.setButton2Visible(value)

    private val discordInfoDismissedFlag = Flag("discord_info_dismissed", false)
    val discordInfoDismissed = discordInfoDismissedFlag.flow
    fun setDiscordInfoDismissed(value: Boolean) = discordInfoDismissedFlag.set(value)
}
