package app.whelk

import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AutoArmTest {
    private fun server(
        kind: ServerKind,
        workspace: String?,
    ) = ServerConfig(name = "s", baseUrl = "http://host", kind = kind, workspace = workspace)

    @Test
    fun `only a whelk server with a workspace is armable`() {
        assertNull("no server, nothing to arm", armableAgentServer(emptyList()))
        assertNull(
            "a whelk server that names no workspace stays plain, never inventing a default",
            armableAgentServer(listOf(server(ServerKind.WHELK_DAEMON, null))),
        )
        assertNull(
            "a blank workspace is no workspace",
            armableAgentServer(listOf(server(ServerKind.WHELK_DAEMON, "   "))),
        )
        assertNull(
            "another agent backend is never auto-armed, only the Whelk Server is",
            armableAgentServer(listOf(server(ServerKind.OPENCODE, "/src"))),
        )
        val armable = server(ServerKind.WHELK_DAEMON, "/src/whelk")
        assertEquals(
            "a Whelk Server with a real workspace is the one that arms",
            armable,
            armableAgentServer(listOf(server(ServerKind.OPENCODE, "/x"), armable)),
        )
    }
}
