package com.music.bitchord.desktop

import com.music.bitchord.data.model.Song
import com.music.bitchord.data.stats.ListeningStats
import com.music.bitchord.data.stats.NameEntry
import com.music.bitchord.data.stats.StoredBucket
import com.music.bitchord.data.stats.TrackEntry
import java.nio.charset.StandardCharsets
import java.time.LocalDate
import java.time.YearMonth
import java.util.Base64
import java.util.prefs.Preferences

/**
 * The listening record this app kept before it shared the phone's [ListeningStats], read once so
 * nobody's Replay starts over. Nothing is written back: the old record stays where it was.
 */
internal object DesktopListeningStats {

    private val preferences: Preferences = Preferences.userRoot().node("com.music.bitchord.desktop.stats")

    /** One track's listening inside a month. */
    data class Entry(val song: Song, val listenedMs: Long, val plays: Int)

    /** A month's listening. */
    data class Bucket(
        val month: String,
        val tracks: MutableMap<String, Entry> = LinkedHashMap(),
        val hours: LongArray = LongArray(24),
        val days: MutableMap<String, Long> = LinkedHashMap(),
    )

    /** Hands the old record to [ListeningStats], unless it has one of its own already. */
    fun migrate() {
        val store = DesktopPersistence()
        if (store.boolean(KEY_MIGRATED, false)) return
        val old = runCatching(::read).getOrDefault(emptyList())
        if (old.isNotEmpty() && ListeningStats.months().isEmpty()) ListeningStats.importAll(converted(old))
        store.saveBoolean(KEY_MIGRATED, true)
    }

    /**
     * The same months in the phone's shape. Plays from before months were kept have none to go to,
     * and the phone's record has no undated one, so they go to the month before the earliest.
     */
    fun converted(buckets: List<Bucket>, today: LocalDate = LocalDate.now()): List<StoredBucket> {
        val dated = buckets.mapNotNull { runCatching { YearMonth.parse(it.month) }.getOrNull() }
        val undated = (dated.minOrNull() ?: YearMonth.from(today)).minusMonths(1)
        return buckets.map { bucket ->
            val entries = bucket.tracks.values
            StoredBucket(
                month = if (bucket.month == LEGACY_MONTH) undated.toString() else bucket.month,
                tracks = entries.map {
                    TrackEntry(
                        id = it.song.videoId,
                        title = it.song.title,
                        artist = it.song.artist,
                        album = it.song.albumName,
                        albumId = it.song.albumId,
                        art = it.song.thumbnailUrl,
                        ms = it.listenedMs,
                        plays = it.plays,
                    )
                },
                artists = named(entries) { song -> ListeningStats.primaryArtist(song.artist) },
                albums = named(entries, sub = { it.artist }, id = { it.albumId }) { it.albumName },
                hours = bucket.hours.toList(),
                days = bucket.days.mapNotNull { (day, ms) ->
                    runCatching { LocalDate.parse(day).dayOfMonth to ms }.getOrNull()
                }.toMap(),
            )
        }
    }

    private fun named(
        entries: Collection<Entry>,
        sub: (Song) -> String? = { null },
        id: (Song) -> String? = { null },
        name: (Song) -> String?,
    ): List<NameEntry> = entries
        .groupBy { name(it.song)?.takeIf(String::isNotBlank) }
        .mapNotNull { (title, plays) ->
            if (title == null) return@mapNotNull null
            val lead = plays.maxBy(Entry::listenedMs).song
            NameEntry(
                name = title,
                sub = sub(lead),
                art = lead.thumbnailUrl,
                id = id(lead),
                ms = plays.sumOf(Entry::listenedMs),
                plays = plays.sumOf(Entry::plays),
            )
        }

    private fun read(): List<Bucket> {
        val stored = DesktopPreferenceChunks.read(preferences, KEY_BUCKETS).orEmpty()
        val buckets = stored.lineSequence()
            .filter(String::isNotBlank)
            .mapNotNull(::decodeBucketLine)
            .fold(LinkedHashMap<String, Bucket>()) { acc, (month, line) ->
                acc.getOrPut(month) { Bucket(month) }.also { applyLine(it, line) }
                acc
            }
        if (buckets.isNotEmpty()) return buckets.values.toList()
        return migrateLegacy()
    }

    /**
     * The flat, undated store this replaced.
     *
     * There is no month to file those plays under, so they go to a bucket no dated period matches:
     * counting them as this month's listening would be a straight invention.
     */
    private fun migrateLegacy(): List<Bucket> {
        val legacy = DesktopPreferenceChunks.read(preferences, KEY_ENTRIES).orEmpty()
            .lineSequence()
            .filter(String::isNotBlank)
            .mapNotNull(::decodeLegacy)
            .toList()
        if (legacy.isEmpty()) return emptyList()
        val bucket = Bucket(LEGACY_MONTH)
        legacy.forEach { bucket.tracks[it.song.videoId] = it }
        return listOf(bucket)
    }

    private fun decodeBucketLine(value: String): Pair<String, List<String>>? {
        val fields = value.split('|').map(::decodeField)
        val month = fields.getOrNull(0)?.takeIf(String::isNotBlank) ?: return null
        return month to fields
    }

    private fun applyLine(bucket: Bucket, fields: List<String>) {
        when (fields.getOrNull(1)) {
            ROW_TRACK -> {
                val id = fields.getOrNull(2)?.takeIf(String::isNotBlank) ?: return
                bucket.tracks[id] = Entry(
                    song = Song(
                        videoId = id,
                        title = fields.getOrElse(3) { "" },
                        artist = fields.getOrElse(4) { "" },
                        thumbnailUrl = fields.getOrElse(5) { "" }.ifBlank { null },
                        albumName = fields.getOrElse(6) { "" }.ifBlank { null },
                        albumId = fields.getOrElse(7) { "" }.ifBlank { null },
                        durationText = fields.getOrElse(8) { "" }.ifBlank { null },
                    ),
                    listenedMs = fields.getOrElse(9) { "" }.toLongOrNull()?.coerceAtLeast(0L) ?: 0L,
                    plays = fields.getOrElse(10) { "" }.toIntOrNull()?.coerceAtLeast(0) ?: 0,
                )
            }
            ROW_HOUR -> {
                val hour = fields.getOrNull(2)?.toIntOrNull()?.takeIf { it in 0..23 } ?: return
                bucket.hours[hour] = fields.getOrNull(3)?.toLongOrNull()?.coerceAtLeast(0L) ?: 0L
            }
            ROW_DAY -> {
                val day = fields.getOrNull(2)?.takeIf(String::isNotBlank) ?: return
                bucket.days[day] = fields.getOrNull(3)?.toLongOrNull()?.coerceAtLeast(0L) ?: 0L
            }
        }
    }

    private fun decodeLegacy(value: String): Entry? {
        val fields = value.split('|').map(::decodeField)
        if (fields.size < 9 || fields[0].isBlank()) return null
        return Entry(
            song = Song(
                videoId = fields[0],
                title = fields[1],
                artist = fields[2],
                thumbnailUrl = fields[3].ifBlank { null },
                albumName = fields[4].ifBlank { null },
                albumId = fields[5].ifBlank { null },
                durationText = fields[6].ifBlank { null },
            ),
            listenedMs = fields[7].toLongOrNull()?.coerceAtLeast(0L) ?: return null,
            plays = fields[8].toIntOrNull()?.coerceAtLeast(0) ?: return null,
        )
    }

    private fun decodeField(value: String): String = runCatching {
        String(Base64.getUrlDecoder().decode(value), StandardCharsets.UTF_8)
    }.getOrDefault("")

    /** Plays carried over from the undated store; no month is theirs. */
    const val LEGACY_MONTH = "0000-00"

    private const val ROW_TRACK = "t"
    private const val ROW_HOUR = "h"
    private const val ROW_DAY = "d"
    private const val KEY_BUCKETS = "buckets"
    private const val KEY_ENTRIES = "entries"
    private const val KEY_MIGRATED = "listening_migrated"
}
