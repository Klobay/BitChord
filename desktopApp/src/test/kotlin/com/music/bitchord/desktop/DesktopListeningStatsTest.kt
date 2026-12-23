package com.music.bitchord.desktop

import com.music.bitchord.data.model.Song
import java.time.LocalDate
import kotlin.test.Test
import kotlin.test.assertEquals

/** The listening this app kept in its own shape, handed to the phone's record without losing any. */
class DesktopListeningStatsTest {

    private fun song(id: String, title: String, artist: String, album: String?) =
        Song(videoId = id, title = title, artist = artist, thumbnailUrl = "art-$id", albumName = album)

    private fun bucket(month: String, vararg tracks: Triple<Song, Long, Int>) =
        DesktopListeningStats.Bucket(month).apply {
            tracks.forEach { (song, ms, plays) -> this.tracks[song.videoId] = DesktopListeningStats.Entry(song, ms, plays) }
        }

    private val today = LocalDate.of(2026, 12, 23)

    @Test
    fun `a month keeps its tracks, hours and days`() {
        val old = bucket("2026-09", Triple(song("a", "Aurora", "Juno Vale", "Glass Season"), 600_000L, 3)).apply {
            hours[22] = 600_000L
            days["2026-09-10"] = 600_000L
        }
        val stored = DesktopListeningStats.converted(listOf(old), today).single()
        assertEquals("2026-09", stored.month)
        assertEquals(listOf("Aurora" to 600_000L), stored.tracks.map { it.title to it.ms })
        assertEquals(600_000L, stored.hours[22])
        assertEquals(mapOf(10 to 600_000L), stored.days)
    }

    @Test
    fun `artists and albums are counted from the tracks they were heard in`() {
        val stored = DesktopListeningStats.converted(
            listOf(
                bucket(
                    "2026-09",
                    Triple(song("a", "Aurora", "Juno Vale", "Glass Season"), 600_000L, 3),
                    Triple(song("b", "Gravity", "Juno Vale", "Glass Season"), 300_000L, 2),
                    Triple(song("c", "Tidal", "Sol Arden", null), 100_000L, 1),
                ),
            ),
            today,
        ).single()
        assertEquals(mapOf("Juno Vale" to 900_000L, "Sol Arden" to 100_000L), stored.artists.associate { it.name to it.ms })
        assertEquals(listOf(Triple("Glass Season", "Juno Vale", 5)), stored.albums.map { Triple(it.name, it.sub, it.plays) })
    }

    @Test
    fun `plays from before months were kept go before the earliest month`() {
        val undated = bucket(DesktopListeningStats.LEGACY_MONTH, Triple(song("a", "Aurora", "Juno Vale", null), 1L, 1))
        assertEquals(
            listOf("2026-02", "2026-03"),
            DesktopListeningStats.converted(listOf(undated, bucket("2026-03")), today).map { it.month },
        )
        assertEquals("2026-11", DesktopListeningStats.converted(listOf(undated), today).single().month)
    }
}
