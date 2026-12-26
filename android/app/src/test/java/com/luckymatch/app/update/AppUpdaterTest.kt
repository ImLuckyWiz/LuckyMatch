package com.luckymatch.app.update

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppUpdaterTest {

    @Test
    fun parsesSemverEdgeCases() {
        assertEquals(Triple(0, 5, 2), AppUpdater.parseSemver("0.5.2"))
        assertEquals(Triple(0, 5, 2), AppUpdater.parseSemver("v0.5.2"))
        assertEquals(Triple(1, 2, 3), AppUpdater.parseSemver("V1.2.3-beta.1+build7"))
        assertEquals(Triple(2, 4, 0), AppUpdater.parseSemver("2.4"))
        assertEquals(Triple(0, 4, 0), AppUpdater.parseSemver(" 0.4.0 "))

        assertNull(AppUpdater.parseSemver(""))
        assertNull(AppUpdater.parseSemver("   "))
        assertNull(AppUpdater.parseSemver("invalid"))
        assertNull(AppUpdater.parseSemver("1"))
        assertNull(AppUpdater.parseSemver("1.2.3.4"))
        assertNull(AppUpdater.parseSemver("v1.2.x"))
    }

    @Test
    fun comparesVersionsCorrectly() {
        assertTrue(AppUpdater.isNewerVersion("0.5.2", "0.4.0"))
        assertTrue(AppUpdater.isNewerVersion("v0.5.2", "0.5.1"))
        assertTrue(AppUpdater.isNewerVersion("1.0.0", "0.9.9"))
        assertTrue(AppUpdater.isNewerVersion("0.10.0", "0.9.9"))

        assertFalse(AppUpdater.isNewerVersion("0.5.2", "0.5.2"))
        assertFalse(AppUpdater.isNewerVersion("v0.5.2", "0.5.2"))
        assertFalse(AppUpdater.isNewerVersion("0.5.1", "0.5.2"))
        assertFalse(AppUpdater.isNewerVersion("0.4.0", "0.5.2"))
        assertFalse(AppUpdater.isNewerVersion("not-a-ver", "0.5.2"))
        assertFalse(AppUpdater.isNewerVersion("0.5.2", "not-a-ver"))
    }
}
