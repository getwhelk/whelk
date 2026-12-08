package app.whelk.sync

import android.content.Context
import app.whelk.R
import app.whelk.core.adapter.SyncClient
import app.whelk.core.storage.DeviceKey
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.core.storage.ServerStore
import app.whelk.core.storage.SyncKey
import app.whelk.core.sync.FieldSync
import app.whelk.core.sync.SyncEngine
import app.whelk.core.sync.SyncFold
import app.whelk.core.sync.SyncKeyInvalidException
import app.whelk.ui.SyncFailure
import app.whelk.ui.syncFailureKind
import app.whelk.ui.syncFailureSentence
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.whelk_core.SyncEvent
import uniffi.whelk_core.SyncStatus
import uniffi.whelk_core.devicePublicKey
import uniffi.whelk_core.syncAdvance
import uniffi.whelk_core.syncBegin
import uniffi.whelk_core.syncLongPollDefaultMs
import uniffi.whelk_core.syncReconnectBackoffMs
import uniffi.whelk_core.syncStatus

class SyncScheduler(
    private val appContext: Context,
    private val servers: ServerStore,
    private val conversations: app.whelk.core.storage.ConversationStore,
    private val fieldSync: FieldSync,
    private val secrets: app.whelk.core.storage.SecretStore,
    private val syncEnabled: StateFlow<Boolean>,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val pushLock = Mutex()
    private val markers = PrefsSyncMarkers(appContext)

    private val fold: SyncFold
        get() = SyncFold(conversations, SyncEngine(SyncClient(secrets)), fieldSync)

    private var facts = syncBegin()

    private val _status = MutableStateFlow(syncStatus(facts))
    val status: StateFlow<SyncStatus> = _status.asStateFlow()

    private var pullJob: Job? = null

    @Synchronized
    private fun advance(event: SyncEvent) {
        facts = syncAdvance(facts, event)
        _status.value = syncStatus(facts)
    }

    fun start() {
        scope.launch {
            combine(syncEnabled, servers.servers()) { enabled, list ->
                enabled && list.any { it.kind == ServerKind.WHELK_DAEMON }
            }.distinctUntilChanged().collect { on ->
                pullJob?.cancel()
                pullJob = null
                if (on) {
                    advance(SyncEvent.Started)
                    pullJob = scope.launch { pullLoop() }
                    poke()
                } else {
                    advance(SyncEvent.Stopped)
                }
            }
        }
    }

    fun poke() {
        scope.launch { pushOnce() }
    }

    private suspend fun pullLoop() {
        while (kotlin.coroutines.coroutineContext[Job]?.isActive != false) {
            val session = session()
            if (session == null) {
                advance(SyncEvent.Failed(appContext.getString(R.string.sync_status_no_key)))
                return
            }
            try {
                pushOnce()
                advance(SyncEvent.FlightBegan)
                fold.catchUp(session.server, session.key, markers)
                advance(SyncEvent.CaughtUp(nowSecs(), facts.pendingToSend))
                fold.pullOnce(session.server, session.key, markers, syncLongPollDefaultMs().toLong())
            } catch (invalid: SyncKeyInvalidException) {
                advance(SyncEvent.Failed(appContext.getString(R.string.sync_status_no_key)))
                return
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (thrown: Exception) {
                noteFailure(thrown, session.server)
                kotlinx.coroutines.delay(syncReconnectBackoffMs(facts.attempt).toLong())
            }
        }
    }

    private suspend fun pushOnce() =
        pushLock.withLock {
            val session = session() ?: return@withLock
            advance(SyncEvent.FlightBegan)
            try {
                val pending = fold.pushAll(session.server, session.key, session.device, markers).toUInt()
                advance(SyncEvent.CaughtUp(nowSecs(), pending))
            } catch (_: SyncKeyInvalidException) {
                advance(SyncEvent.Failed(appContext.getString(R.string.sync_status_no_key)))
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (thrown: Exception) {
                noteFailure(thrown, session.server)
            }
        }

    private fun noteFailure(
        thrown: Exception,
        server: ServerConfig,
    ) {
        android.util.Log.w("WhelkSync", "sync failed", thrown)
        when (val kind = syncFailureKind(thrown)) {
            SyncFailure.Unreachable -> advance(SyncEvent.Unreachable)
            else ->
                advance(
                    SyncEvent.Failed(
                        syncFailureSentence(appContext, kind, server.baseUrl, ""),
                    ),
                )
        }
    }

    private data class Session(
        val server: ServerConfig,
        val key: ByteArray,
        val device: String,
    )

    private suspend fun session(): Session? {
        val server = servers.all().firstOrNull { it.kind == ServerKind.WHELK_DAEMON } ?: return null
        val key = SyncKey.load(appContext) ?: return null
        val device = DeviceKey.loadOrCreate(appContext)?.let { devicePublicKey(it) } ?: return null
        return Session(server, key, device)
    }

    private fun nowSecs(): Long = System.currentTimeMillis() / 1000
}
