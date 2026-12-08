package app.whelk

import android.content.Context
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.settings.WhelkSettings
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HapticsSettingTest {
    private val context: Context =
        InstrumentationRegistry.getInstrumentation().targetContext

    private fun prefs() = context.getSharedPreferences("whelk.settings", Context.MODE_PRIVATE)

    @Test
    fun defaultsOn() {
        prefs().edit().remove(APPLE_KEY).commit()
        assertTrue("haptics are on unless turned off", WhelkSettings(context).haptics.value)
    }

    @Test
    fun survivesARestartUnderApplesKey() {
        val settings = WhelkSettings(context)
        settings.setHaptics(false)

        assertEquals(false, WhelkSettings(context).haptics.value)
        assertNotNull("the key must be Apple's", prefs().all[APPLE_KEY])
        assertEquals(false, prefs().getBoolean(APPLE_KEY, true))

        settings.setHaptics(true)
        assertEquals(true, WhelkSettings(context).haptics.value)
    }

    private companion object {
        const val APPLE_KEY = "hapticsEnabled"
    }
}
