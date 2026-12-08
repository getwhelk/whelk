package app.whelk.agent

import app.whelk.core.TimedSessionEvent
import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.TranscriptState
import app.whelk.core.foldEvents
import app.whelk.core.storage.ServerConfig
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.whelk_core.WatchLink
import uniffi.whelk_core.watchServers

sealed interface WatchEnd {
    data object Unshared : WatchEnd

    data class Refused(
        val error: AdapterError,
    ) : WatchEnd

    companion object {
        fun of(error: AdapterError): WatchEnd =
            if (error is AdapterError.Http && error.status == NOT_FOUND) Unshared else Refused(error)

        private const val NOT_FOUND = 404
    }
}

data class WatchTarget(
    val server: ServerConfig,
    val summary: WhelkHubAdapter.SessionSummary,
)

suspend fun findWatchTarget(
    link: WatchLink,
    hubs: List<ServerConfig>,
    open: suspend (ServerConfig) -> WhelkHubAdapter.SessionSummary,
): WatchTarget? {
    for (url in watchServers(link.url, hubs.map { it.baseUrl })) {
        val server = hubs.firstOrNull { it.baseUrl == url } ?: continue
        val summary =
            try {
                open(server)
            } catch (cancellation: CancellationException) {
                throw cancellation
            } catch (
                @Suppress("TooGenericExceptionCaught") refused: Exception,
            ) {
                continue
            }
        return WatchTarget(server, summary)
    }
    return null
}

class WatchSession(
    private val events: (Long) -> Flow<WhelkHubAdapter.Received>,
    private val clock: () -> Long = System::currentTimeMillis,
) {
    private val rows = mutableListOf<TimedSessionEvent>()
    private val shown = MutableStateFlow(TranscriptState())
    private val stopped = MutableStateFlow<WatchEnd?>(null)
    private val waits = MutableStateFlow<TailWait?>(null)

    val transcript: StateFlow<TranscriptState> = shown.asStateFlow()
    val end: StateFlow<WatchEnd?> = stopped.asStateFlow()
    val waiting: StateFlow<TailWait?> = waits.asStateFlow()

    suspend fun follow() {
        SessionFollower(
            events = events,
            write = { batch, _ -> append(batch) },
            record = { append(listOf(it)) },
            ended = { stopped.value = WatchEnd.of(it) },
            waiting = { waits.value = it },
        ).follow(WhelkHubAdapter.REPLAY_FROM_START)
    }

    private fun append(batch: List<SessionEvent>) {
        val at = clock()
        rows += batch.map { TimedSessionEvent(at, it) }
        shown.value = foldEvents(rows.toList())
    }
}
