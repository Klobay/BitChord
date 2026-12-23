package com.music.bitchord.desktop.shell

import androidx.compose.ui.geometry.Size
import androidx.compose.ui.unit.Density
import com.music.bitchord.ui.navigation.AppDestination
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class PageMoveTest {
    private val home = AppDestination.Tab(TAB_HOME)
    private val library = AppDestination.Tab(TAB_LIBRARY)
    private val album = AppDestination.Release("album")
    private val artist = AppDestination.Release("artist")

    @Test
    fun `tabs move the way the bar goes`() {
        assertEquals(PageMove.TAB_RIGHT, pageMove(home, library, 0, 0, still = false))
        assertEquals(PageMove.TAB_LEFT, pageMove(library, home, 0, 0, still = false))
    }

    @Test
    fun `a page opens over the one under it and closes back onto it`() {
        assertEquals(PageMove.OPEN, pageMove(home, album, 0, 1, still = false))
        assertEquals(PageMove.OPEN, pageMove(album, artist, 1, 2, still = false))
        assertEquals(PageMove.CLOSE, pageMove(artist, album, 2, 1, still = false))
        assertEquals(PageMove.CLOSE, pageMove(album, home, 1, 0, still = false))
        // A tab pressed with pages open drops them all.
        assertEquals(PageMove.CLOSE, pageMove(artist, library, 2, 0, still = false))
    }

    @Test
    fun `nothing moves when animation is reduced`() {
        assertEquals(PageMove.NONE, pageMove(home, library, 0, 0, still = true))
        assertEquals(PageMove.NONE, pageMove(home, album, 0, 1, still = true))
    }

    @Test
    fun `cards lift and rows are washed`() = with(Density(1f)) {
        assertTrue(lifts(Size(160f, 210f)))
        assertTrue(lifts(Size(300f, 120f)))
        assertFalse(lifts(Size(1400f, 56f)))
        assertFalse(lifts(Size(1400f, 160f)))
        assertFalse(lifts(Size(48f, 48f)))
    }
}
