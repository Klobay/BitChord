package com.music.bitchord.desktop

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class DesktopUpdateCheckerTest {

    private val windows = listOf("-windows-x64-setup.exe")

    private fun release(tag: String, vararg assets: String) = """
        {"tag_name":"$tag","body":"Notes","assets":[
        ${assets.joinToString(",") { """{"name":"$it","state":"uploaded","browser_download_url":"https://example.com/$it"}""" }}
        ]}
    """.trimIndent()

    @Test
    fun `a newer release with a Windows installer is offered, by its installer`() {
        val update = DesktopUpdateChecker.updateIn(
            release("v1.12", "BitChord-1.12.apk", "BitChord-1.12-windows-x64-setup.exe"), "1.11.1", windows,
        )
        assertEquals("1.12", update?.version)
        assertEquals("https://example.com/BitChord-1.12-windows-x64-setup.exe", update?.downloadUrl)
    }

    @Test
    fun `a phone-only release is not a desktop update`() {
        assertNull(DesktopUpdateChecker.updateIn(release("v1.12", "BitChord-1.12.apk"), "1.11.1", windows))
        assertNull(DesktopUpdateChecker.updateIn(release("v1.12"), "1.11.1", windows))
    }

    @Test
    fun `the running version and older ones are never offered`() {
        val installer = "BitChord-windows-x64-setup.exe"
        assertNull(DesktopUpdateChecker.updateIn(release("v1.11.1", installer), "1.11.1", windows))
        assertNull(DesktopUpdateChecker.updateIn(release("v1.9", installer), "1.11.1", windows))
    }

    @Test
    fun `a beta is older than the release it leads up to`() {
        assertTrue(DesktopUpdateChecker.isNewer("1.12", "1.12-beta1"))
        assertFalse(DesktopUpdateChecker.isNewer("1.12-beta1", "1.12"))
    }
}
