package app.whelk.agent

import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.WhelkJson
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.WatchLink

class WatchSessionTest {
    private fun received(
        json: String,
        seq: Long,
    ) = WhelkHubAdapter.Received(WhelkJson.decodeFromString(SessionEvent.serializer(), json), json, seq)

    private fun summary(id: String) =
        WhelkHubAdapter.SessionSummary(
            sessionId = id,
            workspace = "/w",
            model = "m",
            looping = false,
            loopRemaining = 0,
            loopTotal = 0,
            scheduled = false,
            intervalSecs = null,
            awaitingYou = false,
            turns = 0,
            status = "idle",
            parentId = null,
            shared = true,
        )

    private fun hub(url: String) = ServerConfig(name = url, baseUrl = url, kind = ServerKind.WHELK_DAEMON)

    @Test
    fun a_revoked_link_ends_the_watch_as_unshared_and_keeps_what_it_showed() =
        runBlocking {
            val cursors = mutableListOf<Long>()
            val session =
                WatchSession(
                    events = { cursor ->
                        cursors += cursor
                        flow {
                            if (cursors.size == 1) {
                                emit(received(USER_START, 1))
                                emit(received(USER_TEXT, 2))
                                emit(received(MESSAGE_START, 3))
                                emit(received(DELTA, 4))
                                emit(received(DONE, 5))
                            } else {
                                throw AdapterException(AdapterError.Http(404, GONE))
                            }
                        }
                    },
                    clock = { 0L },
                )
            withTimeout(10_000) { session.follow() }

            assertEquals(WatchEnd.Unshared, session.end.value)
            assertEquals(WhelkHubAdapter.REPLAY_FROM_START, cursors.first())
            assertEquals(5L, cursors.last())
            val messages = session.transcript.value.messages
            assertEquals(2, messages.size)
            assertEquals("hello", messages.last().text)
            assertNull(session.waiting.value)
        }

    @Test
    fun a_refusal_other_than_404_ends_the_watch_with_its_error() {
        val refused = AdapterError.Http(401, null)
        assertEquals(WatchEnd.Refused(refused), WatchEnd.of(refused))
        assertEquals(WatchEnd.Unshared, WatchEnd.of(AdapterError.Http(404, GONE)))
    }

    @Test
    fun the_link_host_is_tried_first_and_the_first_answer_wins() =
        runBlocking {
            val tried = mutableListOf<String>()
            val target =
                findWatchTarget(
                    WatchLink("http://mini.local:41235", "shr_abc", null),
                    listOf(hub("http://other.local:41235"), hub("http://mini.local:41235")),
                ) { server ->
                    tried += server.baseUrl
                    if (server.baseUrl.contains("mini")) {
                        throw AdapterException(AdapterError.Http(404, GONE))
                    }
                    summary("s1")
                }
            assertEquals(listOf("http://mini.local:41235", "http://other.local:41235"), tried)
            assertEquals("http://other.local:41235", target?.server?.baseUrl)
            assertEquals("s1", target?.summary?.sessionId)
        }

    @Test
    fun no_server_that_answers_is_no_target() =
        runBlocking {
            val target =
                findWatchTarget(WatchLink("http://mini.local:41235", "shr_abc", null), listOf(hub("http://a"))) {
                    throw AdapterException(AdapterError.Http(403, null))
                }
            assertNull(target)
            assertTrue(findWatchTarget(WatchLink("http://a", "shr_abc", null), emptyList()) { summary("x") } == null)
        }

    private companion object {
        const val GONE = """{"error":"no session is shared under this link. The owner may have stopped sharing it."}"""
        const val USER_START = """{"type":"message_start","message_id":"u1","role":"user"}"""
        const val USER_TEXT = """{"type":"message_delta","message_id":"u1","channel":"text","text":"hi"}"""
        const val MESSAGE_START = """{"type":"message_start","message_id":"m1","role":"assistant"}"""
        const val DELTA = """{"type":"message_delta","message_id":"m1","channel":"text","text":"hello"}"""
        const val DONE = """{"type":"done"}"""
    }
}
