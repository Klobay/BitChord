package com.music.bitchord.ui.screens

import com.music.bitchord.data.model.HomeShelf
import com.music.bitchord.data.model.ShelfItem
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SpeedDialFeedTest {
    private fun shelf(title: String, items: Int = 1) = HomeShelf(
        title = title,
        items = List(items) { ShelfItem("$title $it", "", null, videoId = "$title$it", browseId = null) },
    )

    @Test
    fun `listen again leaves the feed for the head of home, the rest keeping their order`() {
        val feed = speedDialFeed(listOf(shelf("Recently played"), shelf("listen again "), shelf("Mixed for you")), true)
        assertEquals("listen again ", feed.speedDial?.title)
        assertEquals(listOf("Recently played", "Mixed for you"), feed.rest.map { it.title })
    }

    @Test
    fun `off leaves the feed exactly as it came`() {
        val shelves = listOf(shelf("Quick picks"), shelf("Listen again"))
        val feed = speedDialFeed(shelves, enabled = false)
        assertNull(feed.speedDial)
        assertEquals(shelves, feed.rest)
    }

    @Test
    fun `an empty listen again is never drawn as an empty grid`() {
        val shelves = listOf(shelf("Listen again", items = 0), shelf("Quick picks"))
        assertNull(speedDialFeed(shelves, true).speedDial)
    }

    @Test
    fun `a feed without the shelf is untouched`() {
        val shelves = listOf(shelf("Quick picks"))
        assertEquals(shelves, speedDialFeed(shelves, true).rest)
    }
}
