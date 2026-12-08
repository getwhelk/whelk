package app.whelk.ui.chat

import app.whelk.core.event.ErrorReason
import app.whelk.core.event.Role
import app.whelk.core.storage.ServerKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.RecapTurn
import uniffi.whelk_core.RosterRow
import uniffi.whelk_core.routeContinuation
import uniffi.whelk_core.routeOffers

class RouteContinuityTest {
    private val rows =
        listOf(
            RosterRow("cloud", ServerKind.ANTHROPIC.wire),
            RosterRow("runtime", ServerKind.OPENAI_COMPAT.wire),
            RosterRow("hub", ServerKind.WHELK_DAEMON.wire),
        )

    @Test
    fun theCoreReadsThisClientsReasonsAndKinds() {
        val offers = routeOffers(ErrorReason.RATE_LIMITED_UNTIL.wire, 500, 100, rows, "hub")!!
        assertEquals("runtime", offers.continueOn)
        assertEquals(500L, offers.retryAt)
        val cloud = routeOffers(ErrorReason.SERVER_UNREACHABLE.wire, null, 0, rows.take(2), "runtime")!!
        assertTrue(cloud.continueIsCloud)
        assertNull(routeOffers(ErrorReason.API_KEY_REJECTED.wire, null, 0, rows, null))
    }

    @Test
    fun theRecapReadsThisClientsRoles() {
        val turns =
            listOf(Role.USER to "Plan a trip.", Role.ASSISTANT to "Three days.", Role.USER to "Add Porto.")
                .map { (role, text) -> RecapTurn(role.name.lowercase(), text) }
        val next = routeContinuation(turns, "Studio", null)!!
        assertEquals(2u, next.promptIndex)
        assertTrue(next.systemPrompt.contains("Person: Plan a trip."))
    }
}
