package com.music.bitchord.ui.player

import com.music.bitchord.data.model.PlaybackSourceType
import com.music.bitchord.data.model.QueueTier
import com.music.bitchord.data.model.Song
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class QueueHeadingTest {
    private fun song(id: String, tier: QueueTier = QueueTier.CONTEXT) =
        Song(videoId = id, title = id, artist = "Artist", thumbnailUrl = null, queueTier = tier)

    private fun primary(vararg next: Song, autoplay: Boolean = false) =
        primaryQueueSection(splitQueue(listOf(song("now")) + next, 0), autoplay)

    @Test
    fun `the first section with something coming up is the one headed continue playing`() {
        assertEquals(QueueSection.USER, primary(song("u", QueueTier.USER_QUEUE), song("c"), autoplay = true))
        assertEquals(QueueSection.CONTEXT, primary(song("c"), song("a", QueueTier.AUTOPLAY), autoplay = true))
        assertEquals(QueueSection.AUTOPLAY, primary(song("a", QueueTier.AUTOPLAY), autoplay = true))
        assertEquals(QueueSection.AUTOPLAY, primary(autoplay = true))
        assertNull(primary(autoplay = false))
    }

    @Test
    fun `the source is named by what was played, never by a raw id`() {
        val named = song("a").copy(playbackSource = "Road Trip", playbackSourceId = "VL1")
        assertEquals("Road Trip", contextSourceName(named, null))
        assertNull(contextSourceName(song("a").copy(playbackSource = "VL1", playbackSourceId = "VL1"), null))
        assertNull(contextSourceName(named.copy(playbackSourceType = PlaybackSourceType.QUEUE), null))
        assertNull(contextSourceName(null, named))
    }

    @Test
    fun `the current track lends its name only to tracks from the same place`() {
        val now = song("now").copy(playbackSource = "Road Trip", playbackSourceId = "VL1")
        val same = song("b").copy(playbackSourceId = "VL1")
        assertEquals("Road Trip", contextSourceName(same, now))
        assertNull(contextSourceName(same.copy(playbackSourceId = "VL2"), now))
    }
}
