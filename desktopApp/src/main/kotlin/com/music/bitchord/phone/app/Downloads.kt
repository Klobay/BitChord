@file:Suppress("PackageDirectoryMismatch")

package com.music.bitchord.download

import com.music.bitchord.data.model.Song
import com.music.bitchord.desktop.DesktopDownloadQueue
import com.music.bitchord.desktop.DesktopDownloadState
import com.music.bitchord.desktop.DesktopPersistence
import com.music.bitchord.desktop.DesktopPreferenceChunks
import com.music.bitchord.phone.android.content.Context
import com.music.bitchord.phone.android.net.Uri
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import java.util.Locale

/** Where a track is between "not on this device" and "on it". */
sealed interface DownloadState {
    data object Queued : DownloadState
    data class Running(val fraction: Float) : DownloadState
    data class Failed(val reason: String) : DownloadState
}

/** The release a set of tracks was asked for as. */
data class DownloadTarget(
    val id: String,
    val title: String,
    val subtitle: String = "",
    val thumbnailUrl: String? = null,
    val playlist: Boolean = false,
)

/** A release downloaded whole, as it is remembered: its tracks by id, in the page's order. */
@Serializable
data class SavedCollection(
    val id: String,
    val title: String,
    val subtitle: String = "",
    val thumbnailUrl: String? = null,
    val playlist: Boolean = false,
    val videoIds: List<String> = emptyList(),
)

/** A [SavedCollection] with the tracks of it that are on disk. */
data class DownloadedCollection(
    val id: String,
    val title: String,
    val subtitle: String,
    val thumbnailUrl: String?,
    val playlist: Boolean,
    val songs: List<Song>,
)

/** The phone's download store as its pages know it, over this app's own [DesktopDownloadQueue]. */
object Downloads {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val preferences = DesktopPersistence().preferences
    private val json = Json { ignoreUnknownKeys = true }
    private val records = ListSerializer(SavedCollection.serializer())

    val active: StateFlow<Map<String, DownloadState>> = DesktopDownloadQueue.active
        .map { rows ->
            rows.mapValues { (_, row) ->
                when (val state = row.state) {
                    DesktopDownloadState.Queued -> DownloadState.Queued
                    is DesktopDownloadState.Running -> DownloadState.Running(state.fraction)
                    is DesktopDownloadState.Failed -> DownloadState.Failed(state.reason)
                }
            }
        }
        .stateIn(scope, SharingStarted.Eagerly, emptyMap())

    /** Which tracks a release's download was asked for, by the release's page. */
    private val _requested = MutableStateFlow<Map<String, Set<String>>>(emptyMap())
    val requested: StateFlow<Map<String, Set<String>>> = _requested.asStateFlow()

    /** Every track on disk, id to file; the window keeps it in step with its own list. */
    private val _saved = MutableStateFlow<Map<String, String>>(emptyMap())
    val saved: StateFlow<Map<String, String>> = _saved.asStateFlow()

    private val _collections = MutableStateFlow(
        runCatching {
            json.decodeFromString(records, DesktopPreferenceChunks.read(preferences, KEY_COLLECTIONS).orEmpty())
        }.getOrDefault(emptyList()).associateBy(SavedCollection::id),
    )
    val collections: StateFlow<Map<String, SavedCollection>> = _collections.asStateFlow()

    /** Takes a track off the disk and out of the window's list; set by the window. */
    @Volatile
    var onDelete: suspend (videoId: String) -> Boolean = { false }

    init {
        // The phone's download manager reads one session's worth of downloads, finished ones
        // included, where the queue here forgets a track the moment it lands.
        scope.launch {
            var before = emptyMap<String, DownloadState>()
            active.collect { now ->
                (now.keys - before.keys).forEach { id ->
                    if (DownloadSession.state.value.items.none { it.videoId == id && !it.progress.settled }) {
                        DesktopDownloadQueue.active.value[id]?.let { DownloadSession.queued(it.song) }
                    }
                }
                now.forEach { (id, state) ->
                    if (before[id] == state) return@forEach
                    when (state) {
                        DownloadState.Queued -> Unit
                        is DownloadState.Running -> DownloadSession.running(id, state.fraction)
                        is DownloadState.Failed -> DownloadSession.failed(id, state.reason)
                    }
                }
                before = now
            }
        }
        scope.launch { DesktopDownloadQueue.finished.collect { DownloadSession.done(it.videoId) } }
    }

    fun onDisk(songs: List<Song>) {
        _saved.value = songs.associate { it.videoId to (it.localUri ?: it.localPath).orEmpty() }
    }

    @Suppress("UNUSED_PARAMETER")
    fun enqueue(context: Context, song: Song, from: String? = null) {
        if (song.videoId in _saved.value) return
        DownloadSession.queued(song, from)
        DesktopDownloadQueue.enqueue(song)
    }

    fun markRequested(browseId: String, videoIds: Collection<String>) {
        _requested.update { it + (browseId to videoIds.toSet()) }
    }

    fun cancel(videoId: String) {
        DesktopDownloadQueue.cancel(videoId)
        DownloadSession.forget(videoId)
    }

    fun dismissFailure(videoId: String) {
        if (active.value[videoId] is DownloadState.Failed) DesktopDownloadQueue.cancel(videoId)
    }

    @Suppress("UNUSED_PARAMETER")
    fun savedUri(context: Context, videoId: String): Uri? =
        _saved.value[videoId]?.takeIf(String::isNotBlank)?.let(::Uri)

    @Suppress("UNUSED_PARAMETER")
    suspend fun delete(context: Context, videoId: String): Boolean = onDelete(videoId)

    fun rememberCollection(target: DownloadTarget, songs: List<Song>) {
        if (songs.isEmpty()) return
        val existing = _collections.value[target.id]
        val record = SavedCollection(
            id = target.id,
            title = target.title,
            subtitle = target.subtitle,
            thumbnailUrl = target.thumbnailUrl ?: existing?.thumbnailUrl,
            playlist = target.playlist,
            videoIds = (songs.map { it.videoId } + existing?.videoIds.orEmpty()).distinct(),
        )
        record { it + (target.id to record) }
    }

    suspend fun deleteCollection(id: String): Boolean {
        val record = _collections.value[id] ?: return false
        val others = _collections.value.values.filter { it.id != id }.flatMapTo(HashSet()) { it.videoIds }
        record { it - id }
        // Only what no other release still holds, so taking off a playlist leaves an album whole.
        record.videoIds.filter { it !in others && it in _saved.value }.forEach { onDelete(it) }
        return true
    }

    fun pageIdFor(id: String): String = PLAYLIST_PREFIX + id

    fun recordIdOf(browseId: String): String? =
        browseId.removePrefix(PLAYLIST_PREFIX).takeIf { it != browseId && it.isNotEmpty() }

    fun savedReleases(onDisk: Map<String, String> = _saved.value): List<SavedCollection> =
        _collections.value.values
            .filter { record -> record.videoIds.any { it in onDisk } }
            .sortedBy { it.title.lowercase(Locale.ROOT) }

    fun collectionsAmong(songs: List<Song>): List<DownloadedCollection> {
        val byId = songs.associateBy { it.videoId }
        return _collections.value.values
            .mapNotNull { record ->
                val tracks = record.videoIds.mapNotNull(byId::get)
                if (tracks.isEmpty()) return@mapNotNull null
                DownloadedCollection(
                    id = record.id,
                    title = record.title,
                    subtitle = record.subtitle,
                    thumbnailUrl = record.thumbnailUrl ?: tracks.firstNotNullOfOrNull { it.thumbnailUrl },
                    playlist = record.playlist,
                    songs = tracks,
                )
            }
            .sortedBy { it.title.lowercase(Locale.ROOT) }
    }

    private fun record(change: (Map<String, SavedCollection>) -> Map<String, SavedCollection>) {
        _collections.update(change)
        DesktopPreferenceChunks.write(
            preferences,
            KEY_COLLECTIONS,
            json.encodeToString(records, _collections.value.values.toList()),
        )
    }

    const val PLAYLIST_PREFIX = "local:playlist:"
    private const val KEY_COLLECTIONS = "download_collections"
}
