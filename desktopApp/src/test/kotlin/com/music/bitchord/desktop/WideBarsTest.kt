package com.music.bitchord.desktop

import com.music.bitchord.desktop.shell.clock
import kotlin.test.Test
import kotlin.test.assertEquals

class WideBarsTest {
    @Test
    fun `the player bar's times read like the player's`() {
        assertEquals("0:00", clock(-1))
        assertEquals("0:07", clock(7))
        assertEquals("3:05", clock(185))
        assertEquals("1:01:01", clock(3661))
    }
}
