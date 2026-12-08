package app.whelk.ui

import app.whelk.core.ondevice.OnDeviceEngine
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.RoutingPreference

class RoutingChoicesTest {
    private val unsupported =
        OnDeviceEngine.Availability.Reason.entries.map {
            OnDeviceEngine.Availability.Unsupported(it)
        }

    @Test
    fun `only on device is offered only where an on-device tier exists`() {
        assertEquals(
            RoutingPreference.entries,
            routingChoices(OnDeviceEngine.Availability.Available, RoutingPreference.AUTOMATIC),
        )
        assertEquals(
            RoutingPreference.entries,
            routingChoices(OnDeviceEngine.Availability.Downloadable, RoutingPreference.AUTOMATIC),
        )
        (unsupported + listOf(null)).forEach {
            assertEquals(
                "$it has no on-device tier",
                listOf(RoutingPreference.AUTOMATIC),
                routingChoices(it, RoutingPreference.AUTOMATIC),
            )
        }
    }

    @Test
    fun `a stored only-on-device choice stays visible so it can be changed`() {
        assertEquals(
            RoutingPreference.entries,
            routingChoices(
                OnDeviceEngine.Availability.Unsupported(OnDeviceEngine.Availability.Reason.NOT_IN_THIS_BUILD),
                RoutingPreference.ALWAYS_ON_DEVICE,
            ),
        )
    }

    @Test
    fun `automatic names the on-device model only where there is one`() {
        assertTrue(RoutingPreference.AUTOMATIC.detail(onDeviceTier = true).contains("on-device"))
        assertFalse(RoutingPreference.AUTOMATIC.detail(onDeviceTier = false).contains("on-device"))
    }
}
