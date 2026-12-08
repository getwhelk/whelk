package app.whelk.ui.chat

import app.whelk.R
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ConversationStore
import app.whelk.core.storage.InMemorySecretStore
import app.whelk.core.storage.RecordStrings
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.core.storage.WhelkRecord
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.whelk_core.SpeakerLabels
import uniffi.whelk_core.bearerForServer

// The seat-pair golden path on Android, headless: a device paired to a Whelk
// Server by seat opens New Chat on a usable, routable chat, not the dead end
// WHK-1827 shipped. This is a JVM unit test, so it cannot drive the SSE socket
// round-trip: WhelkHubAdapter needs an Android Context and a device, and its
// end-to-end stream is covered by the shared whelk-core chat tests, the
// android/core instrumented WhelkHubAdapterTest, and the Apple UI test. This
// test proves the furthest slice a unit test reaches: the seat lease is the
// paired hub's chat credential, the seat-leased hub is a usable chat backend,
// and New Chat opens a conversation that routes to it.
class SeatPairedGoldenPathTest {
    private lateinit var record: WhelkRecord
    private lateinit var store: ConversationStore

    @Before
    fun setUp() {
        record = WhelkRecord.inMemory(ByteArray(32) { 7 })
        store = ConversationStore(record, Strings)
    }

    @After
    fun tearDown() = record.close()

    private val hub =
        ServerConfig(
            id = "hub",
            name = "Your server",
            baseUrl = "http://127.0.0.1:9",
            kind = ServerKind.WHELK_DAEMON,
            defaultModel = "qwen3",
            hasApiKey = false,
        )

    @Test
    fun `the seat lease is the paired hub's chat credential`() {
        val secrets = InMemorySecretStore().apply { setSeatLeaseToken("test-seat-lease") }
        val bearer = bearerForServer(hub.id, secrets.apiKey(hub.id), hub.id, secrets.seatLeaseToken())
        assertEquals("the seat lease is the bearer for the hub it is on", "test-seat-lease", bearer)
    }

    @Test
    fun `a seat-leased hub is a usable chat backend`() {
        val secrets = InMemorySecretStore().apply { setSeatLeaseToken("test-seat-lease") }
        val bearer = bearerForServer(hub.id, secrets.apiKey(hub.id), hub.id, secrets.seatLeaseToken())
        assertTrue(
            "a seat-leased hub answers chat, so New Chat is not a dead end",
            hub.kind.isChatBackend && (hub.hasApiKey || bearer != null),
        )
    }

    @Test
    fun `New Chat opens a conversation that routes to the seat-paired hub`() =
        runBlocking {
            store.create(Conversation(id = "c1", title = "Untitled", serverId = hub.id, modelId = "qwen3"))

            val opened = store.conversation("c1")
            assertNotNull("New Chat must open a conversation on the seat-paired hub", opened)

            val line = openingRoute(opened, listOf(hub))
            assertEquals(
                "the open chat routes to the seat-paired hub, not an add-a-server dead end",
                R.string.empty_transcript_route,
                line.id,
            )
            assertTrue("the hub is named as the answer", line.arguments.contains("Your server"))
            assertTrue("the model is named", line.arguments.contains("qwen3"))
        }

    private object Strings : RecordStrings {
        override val untitledArtifact = "Untitled artifact"
        override val speakers =
            SpeakerLabels(user = "You", assistant = "Assistant", system = "System", toolResult = "Result")
        override val logUnreadable = "This conversation can't be read."
    }
}
