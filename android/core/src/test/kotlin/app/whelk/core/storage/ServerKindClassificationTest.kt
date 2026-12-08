package app.whelk.core.storage

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.serverKindIsChatBackend
import uniffi.whelk_core.serverKinds

class ServerKindClassificationTest {
    @Test
    fun `isChatBackend agrees with the core classification for every kind`() {
        for (kind in ServerKind.entries) {
            assertEquals(
                "${kind.wire}: Kotlin isChatBackend and the core disagree",
                serverKindIsChatBackend(kind.wire),
                kind.isChatBackend,
            )
        }
    }

    @Test
    fun `every modeled wire value is a real core kind`() {
        val core = serverKinds().toSet()
        for (kind in ServerKind.entries) {
            assertTrue(
                "${kind.wire} is not in the core vocabulary ${serverKinds()}",
                kind.wire in core,
            )
        }
    }

    @Test
    fun `every kind is reachable from at least one list`() {
        for (kind in ServerKind.entries) {
            assertTrue(
                "$kind would be unreachable from both the picker and the arm sheet",
                kind.isAgentBackend || kind.isChatBackend,
            )
            assertTrue(kind.displayName.isNotEmpty())
        }
    }

    @Test
    fun `a hub is both a chat backend and an agent backend`() {
        assertTrue(ServerKind.WHELK_DAEMON.isAgentBackend)
        assertTrue(ServerKind.WHELK_DAEMON.isChatBackend)
    }

    @Test
    fun `opencode stays out of the picker`() {
        assertTrue(ServerKind.OPENCODE.isAgentBackend)
        assertFalse(ServerKind.OPENCODE.isChatBackend)
    }

    @Test
    fun `the dsh harness is an agent backend, never a chat one`() {
        assertTrue(ServerKind.ACP_DSH.isAgentBackend)
        assertFalse(ServerKind.ACP_DSH.isChatBackend)
        assertFalse(ServerKind.ACP_DSH.isCloud)
        assertEquals("DeepSeek Harness", ServerKind.ACP_DSH.displayName)
        assertEquals(ServerKind.ACP_DSH, ServerKind.fromWire("acp_dsh"))
    }

    @Test
    fun `the ordinary chat kinds are unchanged`() {
        assertTrue(ServerKind.OPENAI_COMPAT.isChatBackend)
        assertTrue(ServerKind.ANTHROPIC.isChatBackend)
        assertTrue(ServerKind.ON_DEVICE.isChatBackend)

        assertFalse(ServerKind.OPENAI_COMPAT.isAgentBackend)
        assertFalse(ServerKind.ANTHROPIC.isAgentBackend)
        assertFalse(ServerKind.ON_DEVICE.isAgentBackend)
    }

    @Test
    fun `the hub's wire value stays whelk_daemon`() {
        assertTrue(ServerKind.WHELK_DAEMON.wire == "whelk_daemon")
        assertTrue(ServerKind.fromWire("whelk_daemon") == ServerKind.WHELK_DAEMON)
    }

    @Test
    fun `the dsh harness arms on its own session route`() {
        assertEquals("session/dsh", ServerKind.ACP_DSH.sessionPath)
    }

    @Test
    fun `every other kind arms on the ordinary session route`() {
        for (kind in ServerKind.entries.filter { it != ServerKind.ACP_DSH }) {
            assertEquals("${kind.wire} must mint an ordinary session", "session", kind.sessionPath)
        }
    }
}
