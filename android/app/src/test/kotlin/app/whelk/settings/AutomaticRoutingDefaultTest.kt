package app.whelk.settings

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AutomaticRoutingDefaultTest {
    @Test
    fun `nothing stored reads as off, the same as Apple`() {
        assertFalse(WhelkSettings.automaticRoutingFor(null))
    }

    @Test
    fun `the value setup wrote is the value read`() {
        assertTrue(WhelkSettings.automaticRoutingFor(true))
        assertFalse(WhelkSettings.automaticRoutingFor(false))
    }
}
