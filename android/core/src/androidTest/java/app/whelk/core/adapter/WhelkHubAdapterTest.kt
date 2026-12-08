package app.whelk.core.adapter

import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import java.net.HttpURLConnection
import java.net.URL

class WhelkHubAdapterTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private val baseUrl = "http://10.0.2.2:41235"
    private val token = "dev-token"

    private lateinit var adapter: WhelkHubAdapter

    @Before
    fun setUp() {
        adapter = WhelkHubAdapter(context, baseUrl, token)
        assumeTrue("the mock hub is not running on $baseUrl", hubIsUp())
    }

    private fun hubIsUp(): Boolean =
        runCatching {
            val connection = URL("$baseUrl/app").openConnection() as HttpURLConnection
            connection.connectTimeout = 1_000
            connection.readTimeout = 1_000
            connection.setRequestProperty("Authorization", "Bearer $token")
            try {
                connection.responseCode in 200..299
            } finally {
                connection.disconnect()
            }
        }.getOrDefault(false)

    @Test
    fun a_dropped_stream_throws_rather_than_writing_itself_into_the_log() =
        runBlocking {
            val unreachable = WhelkHubAdapter(context, "http://10.0.2.2:1", token)
            val outcome =
                runCatching {
                    withTimeout(10_000) { unreachable.events("no-such-session").toList() }
                }
            assertTrue(
                "a dropped stream must throw; it emitted ${outcome.getOrNull()}",
                outcome.isFailure,
            )
            assertTrue(
                "and it must be an adapter error, not a raw transport one",
                outcome.exceptionOrNull() is AdapterException,
            )
        }

    @Test
    fun diff_returns_the_patch_rather_than_the_envelope() =
        runBlocking {
            val sessionId =
                adapter.createSession(
                    workspace = "~/Projects/whelk",
                    modelEndpoint = "http://10.0.2.2:41234",
                    model = "whelk/mock-7b",
                )
            val raw = adapter.diff(sessionId)
            assertFalse("the JSON envelope survived into the diff", raw.startsWith("{"))
            assertTrue("the diff should carry its own header", raw.startsWith("diff --git "))
            val files = uniffi.whelk_core.parseUnifiedDiff(raw)
            assertEquals("the parser should find one file", 1, files.size)
            assertEquals("README.md", files[0].file)
        }

    @Test
    fun pings_the_hub() =
        runBlocking {
            assertTrue("the handshake should succeed against a live hub", adapter.ping())
        }

    @Test
    fun creates_a_session() =
        runBlocking {
            val sessionId =
                adapter.createSession(
                    workspace = "~/Projects/whelk",
                    modelEndpoint = "http://10.0.2.2:41234",
                    model = "whelk/mock-7b",
                )
            assertTrue("a session id should come back", sessionId.isNotBlank())
        }

    @Test
    fun a_turn_streams_back_as_session_events() =
        runBlocking {
            val sessionId =
                adapter.createSession(
                    workspace = "~/Projects/whelk",
                    modelEndpoint = "http://10.0.2.2:41234",
                    model = "whelk/mock-7b",
                )
            adapter.sendMessage(sessionId, "say something")

            val events =
                withTimeout(30_000) {
                    adapter.events(sessionId).take(3).toList()
                }

            assertTrue("the stream should produce events", events.isNotEmpty())
            assertTrue(
                "every frame should decode to a known event type, not Unrecognized: $events",
                events.none { it.event is SessionEvent.Unrecognized },
            )
            assertTrue(
                "the server must supply a cursor on its frames",
                events.any { it.seq != null },
            )
        }

    @Test
    fun a_mid_turn_message_produces_no_user_event() =
        runBlocking {
            val sessionId =
                adapter.createSession(
                    workspace = "~/Projects/whelk",
                    modelEndpoint = "http://10.0.2.2:41234",
                    model = "whelk/mock-7b",
                )
            adapter.sendMessage(sessionId, "check the system")
            withTimeout(30_000) {
                adapter.events(sessionId).first { it.event is SessionEvent.Permission }
            }
            adapter.sendMessage(sessionId, "actually, stop")

            val afterSteer = mutableListOf<WhelkHubAdapter.Received>()
            withTimeoutOrNull(6_000) {
                adapter.events(sessionId, sinceSeq = null).collect { afterSteer += it }
            }

            assertTrue(
                "the replay must reach past the parked permission, or this proves nothing",
                afterSteer.any { it.event is SessionEvent.Permission },
            )
            val userEvents =
                afterSteer
                    .map { it.event }
                    .filterIsInstance<SessionEvent.Start>()
                    .filter { it.payload.role == Role.USER }
            assertTrue(
                "the server must emit no user event, so the app's own append is the only copy: $userEvents",
                userEvents.isEmpty(),
            )
            assertTrue(
                "the steered text must not come back on the stream",
                afterSteer.none { it.event.toString().contains("actually, stop") },
            )
        }

    @Test
    fun replays_from_a_cursor() =
        runBlocking {
            val sessionId =
                adapter.createSession(
                    workspace = "~/Projects/whelk",
                    modelEndpoint = "http://10.0.2.2:41234",
                    model = "whelk/mock-7b",
                )
            adapter.sendMessage(sessionId, "first turn")
            withTimeout(30_000) { adapter.events(sessionId).take(2).toList() }

            val replayed =
                withTimeout(30_000) {
                    adapter.events(sessionId, sinceSeq = null).take(2).toList()
                }
            assertTrue("a cursorless replay should backfill", replayed.isNotEmpty())
            assertEquals(
                "a cursorless replay must start at the log's first event",
                0L,
                replayed.mapNotNull { it.seq }.minOrNull(),
            )

            val highest = replayed.mapNotNull { it.seq }.maxOrNull()
            if (highest != null) {
                val after =
                    withTimeout(5_000) {
                        runCatching {
                            adapter.events(sessionId, sinceSeq = highest).take(1).toList()
                        }.getOrDefault(emptyList())
                    }
                assertTrue(
                    "resuming past the cursor must not replay what was already written",
                    after.all { (it.seq ?: Long.MAX_VALUE) > highest },
                )
            }
        }

    @Test
    fun a_bad_token_is_refused_rather_than_hanging() =
        runBlocking {
            val wrong = WhelkHubAdapter(context, baseUrl, "not-the-token")
            val thrown =
                runCatching {
                    wrong.createSession("~/x", "http://10.0.2.2:41234", "whelk/mock-7b")
                }.exceptionOrNull()
            assertTrue("an unauthorized create should raise", thrown is AdapterException)
            assertEquals(
                ErrorShape.AUTH,
                when ((thrown as AdapterException).error) {
                    is AdapterError.Http ->
                        if ((thrown.error as AdapterError.Http).status in listOf(401, 403)) {
                            ErrorShape.AUTH
                        } else {
                            ErrorShape.OTHER
                        }
                    else -> ErrorShape.OTHER
                },
            )
        }

    private enum class ErrorShape { AUTH, OTHER }
}
