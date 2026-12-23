package com.music.bitchord.desktop

import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import com.music.bitchord.data.model.SearchHistoryEntity
import com.music.bitchord.data.model.withCorrectedType
import com.music.bitchord.data.settings.AppSettings
import com.music.bitchord.data.settings.LibrarySort
import com.music.bitchord.ui.AppUiHost
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json

// What the phone's pages — Home, Explore, Library, Search, shared from :sharedUi —
// read from the app around them, answered from this computer's own stores.

/** The shared pages' settings and downloads, from the desktop's preferences. */
internal object DesktopAppUiHost : AppUiHost {

    override val swipeToPlayNext: StateFlow<Boolean> = AppSettings.swipeToPlayNext
    override val pinnedPlaylists: StateFlow<List<String>> = AppSettings.pinnedPlaylists
    override val librarySort: StateFlow<LibrarySort> = AppSettings.librarySort

    /** Kept current by the app, which owns the download list — see `BitChordDesktopApp`. */
    val downloaded = MutableStateFlow<Set<String>>(emptySet())

    @Composable
    override fun downloadedIds(): Set<String> {
        val ids by downloaded.collectAsState()
        return ids
    }
}

/**
 * Recent searches as the phone keeps them: the thing that was picked — a track,
 * an album, an artist, a playlist — with its artwork, rather than the words
 * typed to find it. Tapping one goes straight back to it.
 */
internal object DesktopSearchHistory {

    private val persistence = DesktopPersistence()
    private val json = Json { ignoreUnknownKeys = true }
    private val serializer = ListSerializer(SearchHistoryEntity.serializer())

    private val _recent = MutableStateFlow(load())
    val recent: StateFlow<List<SearchHistoryEntity>> = _recent

    /** Puts [entity] at the top, dropping any earlier record of the same thing. */
    fun record(entity: SearchHistoryEntity) {
        if (entity.id.isBlank()) return
        save((listOf(entity) + _recent.value.filterNot { it.id == entity.id }).take(MAX_ENTRIES))
    }

    fun remove(id: String) = save(_recent.value.filterNot { it.id == id })

    fun clear() = save(emptyList())

    private fun save(value: List<SearchHistoryEntity>) {
        _recent.value = value
        persistence.saveString(KEY, json.encodeToString(serializer, value))
    }

    private fun load(): List<SearchHistoryEntity> =
        runCatching { json.decodeFromString(serializer, persistence.string(KEY, "[]")) }.getOrDefault(emptyList())
            .map { it.withCorrectedType() }

    private const val KEY = "search_entities"
    private const val MAX_ENTRIES = 20
}
