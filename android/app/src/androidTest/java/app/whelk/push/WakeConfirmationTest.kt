package app.whelk.push

import androidx.test.platform.app.InstrumentationRegistry
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class WakeConfirmationTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Before
    @After
    fun clearPreferences() {
        context
            .getSharedPreferences("whelk.push", android.content.Context.MODE_PRIVATE)
            .edit()
            .clear()
            .commit()
    }

    @Test
    fun nothingIsConfirmedBeforeAHubAnswers() {
        assertTrue(WakeRegistration.confirmedHubs(context, "https://ntfy.example/a").isEmpty())
    }

    @Test
    fun aHubThatAcceptedIsRemembered() {
        WakeRegistration.recordConfirmed(context, "https://ntfy.example/a", listOf("hub-1"))
        assertEquals(setOf("hub-1"), WakeRegistration.confirmedHubs(context, "https://ntfy.example/a"))
    }

    @Test
    fun aReissuedEndpointStartsFromNothingConfirmed() {
        WakeRegistration.recordConfirmed(context, "https://ntfy.example/old", listOf("hub-1", "hub-2"))
        assertTrue(
            "a new endpoint inherits nothing",
            WakeRegistration.confirmedHubs(context, "https://ntfy.example/new").isEmpty(),
        )
    }

    @Test
    fun oneHubOutOfTwoIsNotConfirmed() {
        val endpoint = "https://ntfy.example/a"
        assertFalse(WakeRegistration.everyHubConfirmed(context, listOf("hub-1", "hub-2")))

        WakeRegistration.recordConfirmed(context, endpoint, listOf("hub-1"))
        assertEquals(setOf("hub-1"), WakeRegistration.confirmedHubs(context, endpoint))
        assertFalse(
            "hub-2 has never heard the endpoint",
            WakeRegistration.confirmedHubs(context, endpoint).containsAll(listOf("hub-1", "hub-2")),
        )

        WakeRegistration.recordConfirmed(context, endpoint, listOf("hub-1", "hub-2"))
        assertTrue(
            WakeRegistration.confirmedHubs(context, endpoint).containsAll(listOf("hub-1", "hub-2")),
        )
    }

    @Test
    fun aPrefixEndpointDoesNotEraseAnother() {
        WakeRegistration.recordConfirmed(context, "https://ntfy.example/abc", listOf("hub-1"))
        assertTrue(WakeRegistration.confirmedHubs(context, "https://ntfy.example/ab").isEmpty())
        assertEquals(
            "the stored endpoint's acknowledgments survive",
            setOf("hub-1"),
            WakeRegistration.confirmedHubs(context, "https://ntfy.example/abc"),
        )
    }

    @Test
    fun confirmationsAccumulateAcrossHubs() {
        val endpoint = "https://ntfy.example/a"
        WakeRegistration.recordConfirmed(context, endpoint, listOf("hub-1"))
        WakeRegistration.recordConfirmed(
            context,
            endpoint,
            WakeRegistration.confirmedHubs(context, endpoint) + "hub-2",
        )
        assertEquals(setOf("hub-1", "hub-2"), WakeRegistration.confirmedHubs(context, endpoint))
    }
}
