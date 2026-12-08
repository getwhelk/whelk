package app.whelk.ui.chat

import app.whelk.R
import app.whelk.core.adapter.ModelInfo
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OpeningRouteTest {
    private fun server(
        id: String = "s1",
        name: String = "Studio",
        kind: ServerKind = ServerKind.OPENAI_COMPAT,
        defaultModel: String? = null,
        cached: List<ModelInfo> = emptyList(),
    ) = ServerConfig(
        id = id,
        name = name,
        baseUrl = "http://192.168.1.10:1234",
        kind = kind,
        defaultModel = defaultModel,
        cachedModels = cached,
    )

    private fun conversation(
        serverId: String? = null,
        modelId: String? = null,
    ) = Conversation(title = "Untitled", serverId = serverId, modelId = modelId)

    @Test
    fun `an empty roster asks for a server rather than naming one`() {
        assertEquals(
            OpeningLine(R.string.empty_transcript_no_server),
            openingRoute(conversation(), emptyList()),
        )
    }

    @Test
    fun `an armed conversation names the harness, not a chat server`() {
        val armed =
            conversation(serverId = "chat").copy(
                agentSessionId = "s1",
                agentHost = "http://pi.local:4096",
                agentHarness = "whelk_daemon",
            )
        val line = openingRoute(armed, listOf(server(id = "chat", name = "Studio")))
        assertEquals(R.string.empty_transcript_armed, line.id)
        val named = line.arguments.single()
        assertTrue("the harness must be named: $named", named.contains("Whelk Server"))
        assertTrue("the host must be named: $named", named.contains("pi.local"))
        assertFalse("a chat server must not be named: $named", named.contains("Studio"))
    }

    @Test
    fun `an unpinned conversation does not name a server the router may not pick`() {
        val servers = listOf(server(id = "chat", name = "Studio", defaultModel = "gemma-4"))
        val line = openingRoute(conversation(), servers)
        assertEquals(OpeningLine(R.string.empty_transcript_router), line)
        assertTrue("nothing may be named on the router path", line.arguments.isEmpty())
    }

    @Test
    fun `a conversation pinned to a backend that answers no chat turn is not named`() {
        val servers =
            listOf(
                server(id = "agent", name = "OpenCode", kind = ServerKind.OPENCODE),
                server(id = "chat", name = "Studio", defaultModel = "gemma-4"),
            )
        val line = openingRoute(conversation(serverId = "agent"), servers)
        assertFalse("a backend that answers no chat turn must not be named: $line", line.arguments.contains("OpenCode"))
    }

    @Test
    fun `a conversation pinned to a hub names the hub, because a hub answers chat`() {
        val servers =
            listOf(
                server(id = "hub", name = "Hub", kind = ServerKind.WHELK_DAEMON, defaultModel = "lmstudio/qwen3"),
            )
        val line = openingRoute(conversation(serverId = "hub"), servers)
        assertTrue("a server answers chat, so it is named: $line", line.arguments.contains("Hub"))
    }

    @Test
    fun `a roster of only the on-device row does have somewhere to go`() {
        val servers = listOf(server(id = "nano", name = "Nano", kind = ServerKind.ON_DEVICE))
        assertEquals(
            OpeningLine(R.string.empty_transcript_router),
            openingRoute(conversation(), servers),
        )
    }

    @Test
    fun `the conversation's own server and model win`() {
        val servers = listOf(server(id = "other", name = "Other"), server(id = "s1", name = "Studio"))
        assertEquals(
            OpeningLine(R.string.empty_transcript_route, listOf("qwen3-30b", "Studio")),
            openingRoute(conversation(serverId = "s1", modelId = "qwen3-30b"), servers),
        )
    }

    @Test
    fun `the server default is used before a cached model`() {
        val servers =
            listOf(
                server(
                    defaultModel = "gemma-4",
                    cached = listOf(ModelInfo(id = "something-else")),
                ),
            )
        assertEquals(
            OpeningLine(R.string.empty_transcript_route, listOf("gemma-4", "Studio")),
            openingRoute(conversation(serverId = "s1"), servers),
        )
    }

    @Test
    fun `a cached model is used when nothing else names one`() {
        val servers = listOf(server(cached = listOf(ModelInfo(id = "qwen3-30b"))))
        assertEquals(
            OpeningLine(R.string.empty_transcript_route, listOf("qwen3-30b", "Studio")),
            openingRoute(conversation(serverId = "s1"), servers),
        )
    }

    @Test
    fun `a server whose models are unknown says so rather than guessing`() {
        val line = openingRoute(conversation(serverId = "s1"), listOf(server()))
        assertEquals(R.string.empty_transcript_no_model, line.id)
        assertEquals(listOf("Studio"), line.arguments)
    }
}
