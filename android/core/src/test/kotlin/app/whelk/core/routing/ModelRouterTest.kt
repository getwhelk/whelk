package app.whelk.core.routing

import app.whelk.core.adapter.ChatMessage
import app.whelk.core.adapter.ChatRequest
import app.whelk.core.adapter.MessageAttachment
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import app.whelk.core.ondevice.NoOnDeviceEngine
import app.whelk.core.ondevice.OnDeviceEngine
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.RoutingPreference
import uniffi.whelk_core.RoutingRefusal
import uniffi.whelk_core.routingRefusalKey

class ModelRouterTest {
    private class FakeEngine(
        private val availability: OnDeviceEngine.Availability,
        override val inputTokenLimit: Int? = 4000,
        override val acceptsImages: Boolean = false,
    ) : OnDeviceEngine {
        override val displayName = "Fake Nano"

        override val modelId = "fake-nano"

        override suspend fun availability() = availability

        override fun stream(request: ChatRequest): Flow<SessionEvent> = emptyFlow()
    }

    private val server = ServerConfig(name = "mac-studio", baseUrl = "http://mac-studio.local:1234")

    private val onDeviceRow =
        ServerConfig(
            name = "Fake Nano",
            baseUrl = "whelk://on-device",
            kind = ServerKind.ON_DEVICE,
            defaultModel = "fake-nano",
        )

    private val hub =
        ServerConfig(
            name = "Whelk Server",
            baseUrl = "http://mac-studio.local:41235",
            kind = ServerKind.WHELK_DAEMON,
            defaultModel = "whelk/general",
        )

    private val runtime =
        ServerConfig(name = "ollama", baseUrl = "http://nas.local:11434", defaultModel = "llama3")

    private val cloud =
        ServerConfig(
            name = "Anthropic",
            baseUrl = "https://api.anthropic.com",
            kind = ServerKind.ANTHROPIC,
            defaultModel = "cloud-model",
        )

    private fun request(
        text: String = "hello",
        attachments: List<MessageAttachment> = emptyList(),
    ) = ChatRequest(
        model = "qwen3-30b",
        messages = listOf(ChatMessage(Role.USER, text, attachments)),
    )

    private suspend fun route(
        preference: RoutingPreference = RoutingPreference.AUTOMATIC,
        engine: OnDeviceEngine? = null,
        servers: List<ServerConfig> = listOf(server),
        request: ChatRequest = request(),
        chosen: ServerConfig? = servers.firstOrNull { it.kind == ServerKind.OPENAI_COMPAT },
        model: String? = "qwen3-30b".takeIf { chosen != null },
    ) = ModelRouter.route(
        request = request,
        preference = preference,
        engine = engine,
        servers = servers,
        serverId = chosen?.id,
        model = model,
    )

    @Test
    fun `a model server you run takes a turn before the on-device model`() =
        runTest {
            val route =
                route(
                    engine = FakeEngine(OnDeviceEngine.Availability.Available),
                    servers = listOf(onDeviceRow, server),
                )
            assertEquals(Route.Server(server, "qwen3-30b"), route)
        }

    @Test
    fun `with nothing chosen, Whelk Server comes first`() =
        runTest {
            val route =
                route(
                    engine = FakeEngine(OnDeviceEngine.Availability.Available),
                    servers = listOf(cloud, onDeviceRow, runtime, hub),
                    chosen = null,
                )
            assertEquals(Route.Server(hub, "whelk/general"), route)
        }

    @Test
    fun `with nothing chosen, a runtime you run comes before the device and the cloud`() =
        runTest {
            val route =
                route(
                    engine = FakeEngine(OnDeviceEngine.Availability.Available),
                    servers = listOf(cloud, onDeviceRow, runtime),
                    chosen = null,
                )
            assertEquals(Route.Server(runtime, "llama3"), route)
        }

    @Test
    fun `with nothing chosen, the device comes before the cloud`() =
        runTest {
            val route =
                route(
                    engine = FakeEngine(OnDeviceEngine.Availability.Available),
                    servers = listOf(cloud, onDeviceRow),
                    chosen = null,
                )
            assertTrue(route is Route.OnDevice)
        }

    @Test
    fun `with no on-device row in the roster a turn goes to a server`() =
        runTest {
            val route = route(engine = NoOnDeviceEngine)
            assertEquals(Route.Server(server, "qwen3-30b"), route)
        }

    @Test
    fun `a long turn moves to the next tier rather than being truncated on device`() =
        runTest {
            val route =
                route(
                    engine = FakeEngine(OnDeviceEngine.Availability.Available, inputTokenLimit = 10),
                    servers = listOf(cloud, onDeviceRow),
                    request = request("x".repeat(1000)),
                    chosen = null,
                )
            assertEquals(
                Route.Server(cloud, "cloud-model", RoutingRefusal.ON_DEVICE_TOO_LONG),
                route,
            )
        }

    private val imageAttachment =
        MessageAttachment(
            kind = MessageAttachment.Kind.IMAGE,
            mimeType = "image/png",
            base64 = "AAAA",
        )

    @Test
    fun `an image turn leaves a device that does not take images`() =
        runTest {
            val route =
                route(
                    engine = FakeEngine(OnDeviceEngine.Availability.Available, acceptsImages = false),
                    servers = listOf(cloud, onDeviceRow),
                    request = request(attachments = listOf(imageAttachment)),
                    chosen = null,
                )
            assertEquals(
                Route.Server(cloud, "cloud-model", RoutingRefusal.ON_DEVICE_TOO_LONG),
                route,
            )
        }

    @Test
    fun `an image turn stays on a device that takes images`() =
        runTest {
            val route =
                route(
                    engine = FakeEngine(OnDeviceEngine.Availability.Available, acceptsImages = true),
                    servers = listOf(cloud, onDeviceRow),
                    request = request(attachments = listOf(imageAttachment)),
                    chosen = null,
                )
            assertTrue(route is Route.OnDevice)
        }

    @Test
    fun `a turn that runs where it was sent carries no reason`() =
        runTest {
            val route =
                route(
                    engine = FakeEngine(OnDeviceEngine.Availability.Available),
                    servers = listOf(cloud, onDeviceRow),
                    chosen = null,
                )
            assertEquals(null, route.movedBecause)
        }

    @Test
    fun `each reason for moving reaches the route`() =
        runTest {
            val cases:
                List<Pair<OnDeviceEngine.Availability, RoutingRefusal>> =
                listOf(
                    OnDeviceEngine.Availability.Downloadable to
                        RoutingRefusal.ON_DEVICE_NOT_DOWNLOADED,
                    OnDeviceEngine.Availability.Unsupported(
                        OnDeviceEngine.Availability.Reason.NOT_IN_THIS_BUILD,
                    ) to RoutingRefusal.ON_DEVICE_UNSUPPORTED,
                )
            for ((availability, expected) in cases) {
                val route =
                    route(
                        engine = FakeEngine(availability),
                        servers = listOf(cloud, onDeviceRow),
                        chosen = null,
                    )
                assertEquals(
                    "wrong reason for $availability",
                    Route.Server(cloud, "cloud-model", expected),
                    route,
                )
            }
        }

    @Test
    fun `always-on-device runs on the device even with a server chosen`() =
        runTest {
            val route =
                route(
                    preference = RoutingPreference.ALWAYS_ON_DEVICE,
                    engine = FakeEngine(OnDeviceEngine.Availability.Available),
                    servers = listOf(hub, server, onDeviceRow),
                )
            assertTrue(route is Route.OnDevice)
        }

    @Test
    fun `always-on-device refuses rather than silently using a server`() =
        runTest {
            val route =
                route(
                    preference = RoutingPreference.ALWAYS_ON_DEVICE,
                    engine = NoOnDeviceEngine,
                )
            assertEquals(
                Route.Unroutable(routingRefusalKey(RoutingRefusal.ON_DEVICE_UNSUPPORTED)),
                route,
            )
        }

    @Test
    fun `always-on-device distinguishes not-downloaded from unsupported`() =
        runTest {
            val route =
                route(
                    preference = RoutingPreference.ALWAYS_ON_DEVICE,
                    engine = FakeEngine(OnDeviceEngine.Availability.Downloadable),
                    servers = listOf(server, onDeviceRow),
                )
            assertEquals(
                Route.Unroutable(routingRefusalKey(RoutingRefusal.ON_DEVICE_NOT_DOWNLOADED)),
                route,
            )
        }

    @Test
    fun `always-on-device says the turn is too long rather than blaming the device`() =
        runTest {
            val route =
                route(
                    preference = RoutingPreference.ALWAYS_ON_DEVICE,
                    engine = FakeEngine(OnDeviceEngine.Availability.Available, inputTokenLimit = 10),
                    servers = listOf(server, onDeviceRow),
                    request = request("x".repeat(1000)),
                )
            assertEquals(
                Route.Unroutable(routingRefusalKey(RoutingRefusal.ON_DEVICE_TOO_LONG)),
                route,
            )
        }

    @Test
    fun `an empty roster is refused rather than routed nowhere`() =
        runTest {
            val route = route(engine = NoOnDeviceEngine, servers = emptyList())
            assertEquals(Route.Unroutable(routingRefusalKey(RoutingRefusal.NO_SERVER)), route)
        }
}
