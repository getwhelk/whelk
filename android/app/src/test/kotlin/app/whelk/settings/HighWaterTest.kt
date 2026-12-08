package app.whelk.settings

import org.junit.Assert.assertEquals
import org.junit.Test

class HighWaterTest {
    @Test
    fun aLaterNowRaisesTheMark() {
        assertEquals(200, WhelkSettings.nextHighWater(100, 200))
    }

    @Test
    fun anEarlierNowNeverLowersTheMark() {
        assertEquals(200, WhelkSettings.nextHighWater(200, 100))
    }

    @Test
    fun aFreshMarkTakesTheFirstNow() {
        assertEquals(1_700_000_000, WhelkSettings.nextHighWater(0, 1_700_000_000))
    }

    @Test
    fun anEqualNowIsIdempotent() {
        assertEquals(150, WhelkSettings.nextHighWater(150, 150))
    }
}
