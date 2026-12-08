package app.whelk.ui

import app.whelk.core.storage.ServerKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AddServerFlowTest {
    @Test
    fun `OpenCode is an agent backend, not a chat endpoint, so no chat test runs for it`() {
        assertTrue("OpenCode runs Work, so it lands under the agent backends", ServerKind.OPENCODE.isAgentBackend)
        assertFalse(
            "OpenCode has no chat adapter, so the chat picker never lists it",
            ServerKind.OPENCODE.isChatBackend,
        )
        assertFalse(
            "the form saves an OpenCode address without a chat test",
            kindOffersConnectionTest(ServerKind.OPENCODE),
        )
    }

    @Test
    fun `every other kind the form adds offers a connection test`() {
        assertTrue(kindOffersConnectionTest(ServerKind.WHELK_DAEMON))
        assertTrue(kindOffersConnectionTest(ServerKind.OPENAI_COMPAT))
        assertTrue(kindOffersConnectionTest(ServerKind.ANTHROPIC))
    }

    @Test
    fun `a roster pairing code decodes to the roster apply path`() {
        assertEquals(
            CodeRoute.ROSTER,
            routeForCode(
                isSeatInvite = false,
                decodesAsRoster = true,
                looksLikeLink = true,
                hasWhelkServer = false,
            ),
        )
    }

    @Test
    fun `a seat invite always joins a seat, even over a roster read`() {
        assertEquals(
            CodeRoute.SEAT_INVITE,
            routeForCode(
                isSeatInvite = true,
                decodesAsRoster = false,
                looksLikeLink = true,
                hasWhelkServer = true,
            ),
        )
    }

    @Test
    fun `a bare code joins a seat on the Whelk Server that is already paired`() {
        assertEquals(
            CodeRoute.SEAT_CODE,
            routeForCode(
                isSeatInvite = false,
                decodesAsRoster = false,
                looksLikeLink = false,
                hasWhelkServer = true,
            ),
        )
    }

    @Test
    fun `a bare code with no paired server has nothing to join, so it is a problem`() {
        assertEquals(
            CodeRoute.PROBLEM,
            routeForCode(
                isSeatInvite = false,
                decodesAsRoster = false,
                looksLikeLink = false,
                hasWhelkServer = false,
            ),
        )
    }

    @Test
    fun `an unreadable whelk link is a problem the person reads`() {
        assertEquals(
            CodeRoute.PROBLEM,
            routeForCode(
                isSeatInvite = false,
                decodesAsRoster = false,
                looksLikeLink = true,
                hasWhelkServer = true,
            ),
        )
    }
}
