package app.whelk.ui

import app.whelk.core.ondevice.OnDeviceEngine
import org.junit.Assert.assertEquals
import org.junit.Test

class OnDeviceAvailabilityTest {
    private val unsupported =
        OnDeviceEngine.Availability.Reason.entries.map {
            OnDeviceEngine.Availability.Unsupported(it)
        }

    @Test
    fun `only an available model can answer now`() {
        assertEquals(true, OnDeviceEngine.Availability.Available.isReadyNow())
        assertEquals(
            "the weights are not there yet, and no reason is printed on that step",
            false,
            OnDeviceEngine.Availability.Downloadable.isReadyNow(),
        )
        assertEquals("still checking is not an answer", false, null.isReadyNow())
        unsupported.forEach {
            assertEquals("${it.reason} cannot answer", false, it.isReadyNow())
        }
    }

    @Test
    fun `adding is a wider question than answering, and the download is the gap`() {
        assertEquals(true, OnDeviceEngine.Availability.Downloadable.isAddable())
        assertEquals(false, OnDeviceEngine.Availability.Downloadable.isReadyNow())

        assertEquals(
            OnDeviceEngine.Availability.Available.isAddable(),
            OnDeviceEngine.Availability.Available.isReadyNow(),
        )
        assertEquals(null.isAddable(), null.isReadyNow())
        unsupported.forEach { assertEquals(it.isAddable(), it.isReadyNow()) }
    }
}
