package app.whelk.agent

import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.WhelkJson
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SessionFollowerTest {
    private val unreachable =
        AdapterException(AdapterError.Network(AdapterError.Kind.CONNECTION_LOST, "refused"))

    private fun received(
        json: String,
        seq: Long,
    ) = WhelkHubAdapter.Received(WhelkJson.decodeFromString(SessionEvent.serializer(), json), json, seq)

    private class Probe {
        val cursors = mutableListOf<Long>()
        val waits = mutableListOf<TailWait?>()
        val pauses = mutableListOf<Long>()
        val written = mutableListOf<Pair<Int, Long?>>()
        val recorded = mutableListOf<SessionEvent>()
        val ended = mutableListOf<AdapterError>()
    }

    private fun follower(
        probe: Probe,
        onWrite: (Long?) -> Unit = {},
        answer: (attempt: Int) -> Flow<WhelkHubAdapter.Received>,
    ) = SessionFollower(
        events = { cursor ->
            probe.cursors += cursor
            answer(probe.cursors.size)
        },
        write = { events, cursor ->
            probe.written += events.size to cursor
            onWrite(cursor)
        },
        record = { probe.recorded += it },
        ended = { probe.ended += it },
        waiting = { probe.waits += it },
        pause = { probe.pauses += it },
        now = { 0u },
    )

    @Test
    fun an_outage_longer_than_three_attempts_shows_the_wait_and_resumes_from_the_cursor() =
        runBlocking {
            val probe = Probe()
            val resumed = CompletableDeferred<Unit>()
            val follower =
                follower(probe, onWrite = { if (it == 5L) resumed.complete(Unit) }) { attempt ->
                    flow {
                        when (attempt) {
                            1 -> {
                                emit(received(MESSAGE_END, 4))
                                throw unreachable
                            }
                            in 2..7 -> throw unreachable
                            else -> {
                                emit(received(DONE, 5))
                                awaitCancellation()
                            }
                        }
                    }
                }

            val job = launch { follower.follow(-1) }
            withTimeout(10_000) { resumed.await() }
            val waits = probe.waits.toList()
            job.cancelAndJoin()

            assertEquals(listOf(-1L, 4L, 4L, 4L, 4L, 4L, 4L, 4L), probe.cursors)
            assertEquals(listOf(2, 3, 4, 5, 6, 7, 8, null), waits.map { it?.attempt })
            assertEquals(listOf(1L, 1L, 2L, 3L, 5L, 10L, 20L), waits.filterNotNull().map { it.seconds })
            assertEquals(
                listOf(300L, 600L, 1_200L, 2_400L, 4_800L, 9_600L, 19_200L),
                probe.pauses.take(7),
            )
            assertEquals(listOf(1 to 4L, 1 to 5L), probe.written)
            assertTrue("an outage is not a stop", probe.recorded.isEmpty())
        }

    @Test
    fun a_session_the_server_no_longer_has_ends_the_tail() =
        runBlocking {
            val probe = Probe()
            val gone = AdapterError.Http(404, null)
            follower(probe) { flow { throw AdapterException(gone) } }.follow(3)

            assertEquals(listOf(3L), probe.cursors)
            assertEquals(listOf<AdapterError>(gone), probe.ended)
            assertTrue(probe.pauses.isEmpty())
        }

    @Test
    fun the_refusals_that_end_a_tail_come_from_whelk_core() {
        assertTrue(SessionFollower.endsTheSession(AdapterError.Http(401, null)))
        assertTrue(SessionFollower.endsTheSession(AdapterError.ServerRefused("No seat.")))
        assertFalse(SessionFollower.endsTheSession(AdapterError.Http(502, null)))
        assertFalse(
            SessionFollower.endsTheSession(
                AdapterError.Http(403, """{"error":"This workspace is not on your roster."}"""),
            ),
        )
        assertFalse(
            SessionFollower.endsTheSession(AdapterError.Network(AdapterError.Kind.CONNECTION_LOST, "refused")),
        )
    }

    private companion object {
        const val MESSAGE_END = """{"type":"message_end","message_id":"m1","stop_reason":"natural"}"""
        const val DONE = """{"type":"done"}"""
    }
}
