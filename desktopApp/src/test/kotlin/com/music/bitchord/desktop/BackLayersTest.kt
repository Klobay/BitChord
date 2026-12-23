package com.music.bitchord.desktop

import androidx.activity.compose.BackLayers
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class BackLayersTest {
    @Test
    fun `back closes the newest layer still open`() {
        val layers = BackLayers()
        val closed = mutableListOf<String>()
        val search: () -> Unit = { closed += "search" }
        val alert: () -> Unit = { closed += "alert" }
        layers.push(search)
        layers.push(alert)

        assertTrue(layers.dispatch())
        layers.remove(alert)
        assertTrue(layers.dispatch())
        layers.remove(search)

        assertEquals(listOf("alert", "search"), closed)
        assertFalse(layers.dispatch())
    }
}
