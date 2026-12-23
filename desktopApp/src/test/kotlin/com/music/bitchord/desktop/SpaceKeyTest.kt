package com.music.bitchord.desktop

import com.music.bitchord.desktop.shell.SpaceKey
import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class SpaceKeyTest {
    @Test
    fun `a press counts once however long it is held`() {
        val space = SpaceKey()
        assertTrue(space.typed())
        assertFalse(space.typed())
        space.released()
        assertTrue(space.typed())
    }
}
