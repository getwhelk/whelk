package app.whelk.agent

import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.WhelkJson
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import uniffi.whelk_core.SessionTail
import uniffi.whelk_core.TailDecision
import uniffi.whelk_core.tailEndsOnRefusal
import uniffi.whelk_core.tailStoppedEventJson

data class TailWait(
    val attempt: Int,
    val seconds: Long,
) {
    companion object {
        fun of(
            failures: UInt,
            afterMillis: ULong,
        ): TailWait = TailWait(failures.toInt() + 1, ((afterMillis + 999u) / 1000u).toLong())
    }
}

class SessionFollower(
    private val events: (Long) -> Flow<WhelkHubAdapter.Received>,
    private val write: suspend (List<SessionEvent>, Long?) -> Unit,
    private val record: suspend (SessionEvent) -> Unit,
    private val ended: suspend (AdapterError) -> Unit,
    private val waiting: (TailWait?) -> Unit,
    private val pause: suspend (Long) -> Unit = { delay(it) },
    private val now: () -> ULong = ::monotonicMillis,
) {
    suspend fun follow(since: Long) {
        val tail = SessionTail(since, now())
        var waited = false
        while (true) {
            try {
                events(tail.cursor()).collect { received ->
                    if (waited) {
                        waited = false
                        waiting(null)
                    }
                    if (!carryOut(tail, tail.received(received.raw, received.seq, now()))) throw StopTail
                }
                waited = true
                if (!carryOut(tail, tail.streamEnded(now()))) return
            } catch (stop: StopTail) {
                return
            } catch (cancellation: CancellationException) {
                throw cancellation
            } catch (refused: AdapterException) {
                if (endsTheSession(refused.error)) {
                    runRecording { ended(refused.error) }
                    waiting(null)
                    return
                }
                waited = true
                if (!carryOut(tail, tail.transportFailed(now()))) return
            } catch (
                @Suppress("TooGenericExceptionCaught") failure: Exception,
            ) {
                waited = true
                if (!carryOut(tail, tail.transportFailed(now()))) return
            }
        }
    }

    private suspend fun carryOut(
        tail: SessionTail,
        decision: TailDecision,
    ): Boolean =
        when (decision) {
            is TailDecision.Idle -> true
            is TailDecision.Stop -> {
                decodeOrNull(tailStoppedEventJson(decision.reason))?.let { stopped ->
                    runRecording { record(stopped) }
                }
                waiting(null)
                false
            }
            is TailDecision.Reconnect -> {
                waiting(TailWait.of(tail.failures(), decision.afterMillis))
                pause(decision.afterMillis.toLong())
                true
            }
            is TailDecision.Flush -> {
                val events = decision.eventsJson.map { line -> decodeOrNull(line) }
                if (events.any { it == null }) {
                    false
                } else {
                    val written = runRecording { write(events.filterNotNull(), decision.cursor) }
                    carryOut(tail, if (written) tail.writeSucceeded(now()) else tail.writeFailed(now()))
                }
            }
        }

    private suspend fun runRecording(block: suspend () -> Unit): Boolean =
        try {
            block()
            true
        } catch (cancellation: CancellationException) {
            throw cancellation
        } catch (
            @Suppress("TooGenericExceptionCaught") ignored: Exception,
        ) {
            false
        }

    private object StopTail : Exception(null, null, false, false)

    companion object {
        fun endsTheSession(error: AdapterError): Boolean =
            when (error) {
                is AdapterError.Http -> tailEndsOnRefusal(error.status.toUShort(), error.serverMessage)
                is AdapterError.ServerRefused, is AdapterError.ProtocolMismatch -> true
                else -> false
            }

        private fun decodeOrNull(line: String): SessionEvent? =
            runCatching { WhelkJson.decodeFromString(SessionEvent.serializer(), line) }.getOrNull()

        fun monotonicMillis(): ULong = (System.nanoTime() / 1_000_000L).toULong()
    }
}
