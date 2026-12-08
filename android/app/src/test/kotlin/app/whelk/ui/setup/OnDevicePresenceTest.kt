package app.whelk.ui.setup

import app.whelk.core.ondevice.OnDeviceEngine
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OnDevicePresenceTest {
    @Test
    fun `an available model is ready and selectable`() {
        val presence = OnDeviceEngine.Availability.Available.setupPresence { "unused" }
        assertEquals(OnDevicePresence.Ready, presence)
        assertTrue("a ready model is the pre-armed default", presence.available)
    }

    @Test
    fun `a downloadable model is shown with its reason, never hidden`() {
        val presence = OnDeviceEngine.Availability.Downloadable.setupPresence { "Not downloaded yet." }
        assertEquals(
            "a supported model that is not downloaded shows the reason, so it is not a silent gap",
            OnDevicePresence.Recoverable("Not downloaded yet."),
            presence,
        )
        assertFalse("a downloadable model is not the default until it is ready", presence.available)
    }

    @Test
    fun `an unsupported device and an unchecked state show nothing`() {
        OnDeviceEngine.Availability.Reason.entries.forEach { reason ->
            val presence = OnDeviceEngine.Availability.Unsupported(reason).setupPresence { "reason" }
            assertEquals("no action on this device makes $reason answer", OnDevicePresence.Absent, presence)
        }
        val nothing: OnDeviceEngine.Availability? = null
        assertEquals(OnDevicePresence.Absent, nothing.setupPresence { "reason" })
    }
}
