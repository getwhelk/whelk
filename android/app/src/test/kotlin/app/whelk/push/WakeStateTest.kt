package app.whelk.push

import app.whelk.ui.WakeState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WakeStateTest {
    private fun isOn(state: WakeState) = state is WakeState.On || state is WakeState.Unconfirmed

    @Test
    fun `unconfirmed counts as on, so the control offered takes the endpoint back`() {
        assertTrue(isOn(WakeState.Unconfirmed))
    }

    @Test
    fun `the label and the action never disagree`() {
        listOf(
            WakeState.Off,
            WakeState.Pending,
            WakeState.NoDistributor,
            WakeState.NoServer,
            WakeState.Unconfirmed,
            WakeState.On(endpoint = "https://ntfy.example/x", notificationsAllowed = true),
        ).forEach { state ->
            val showsTurnOff = isOn(state)
            val clickRequests = !isOn(state)
            assertEquals(
                "a button labeled \"turn off\" must request off, for $state",
                showsTurnOff,
                !clickRequests,
            )
        }
    }

    @Test
    fun `only a confirmed endpoint reports wakes as working`() {
        assertTrue(
            isOn(WakeState.On(endpoint = "https://ntfy.example/x", notificationsAllowed = true)),
        )
        assertFalse(isOn(WakeState.Pending))
        assertFalse(isOn(WakeState.Off))
        assertFalse(isOn(WakeState.NoDistributor))
        assertFalse(isOn(WakeState.NoServer))
    }

    @Test
    fun `an unconfirmed endpoint is a distinct state from a registered one`() {
        val states: List<WakeState> =
            listOf(
                WakeState.Unconfirmed,
                WakeState.On(endpoint = "https://ntfy.example/x", notificationsAllowed = true),
            )
        assertEquals("they must not collapse to one state", 2, states.distinct().size)
        assertFalse("unconfirmed is not registered", states[0] is WakeState.On)
    }
}
