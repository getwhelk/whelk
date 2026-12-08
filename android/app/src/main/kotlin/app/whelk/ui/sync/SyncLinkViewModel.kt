package app.whelk.ui.sync

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import app.whelk.AppContainer
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.SyncClient
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.core.storage.SyncKey
import app.whelk.core.sync.SyncLinkDriver
import app.whelk.core.sync.SyncLinkFailure
import app.whelk.whelk
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

sealed interface SyncLinkPhase {
    data object Choose : SyncLinkPhase

    data object Working : SyncLinkPhase

    data class ShowId(
        val id: String,
    ) : SyncLinkPhase

    data class HolderConfirm(
        val code: String,
    ) : SyncLinkPhase

    data object EnterId : SyncLinkPhase

    data class JoinerConfirm(
        val code: String,
    ) : SyncLinkPhase

    data object Done : SyncLinkPhase

    data class Failed(
        val reason: Reason,
    ) : SyncLinkPhase

    enum class Reason {
        NO_SERVER,
        NO_KEY,
        CRYPTO,
        OUT_OF_ORDER,
        TIMED_OUT,
        TRANSPORT,
    }
}

class SyncLinkViewModel(
    application: Application,
) : AndroidViewModel(application) {
    private val container: AppContainer = application.whelk

    private val _phase = MutableStateFlow<SyncLinkPhase>(SyncLinkPhase.Choose)
    val phase: StateFlow<SyncLinkPhase> = _phase.asStateFlow()

    private var holder: SyncLinkDriver.Holder? = null
    private var joiner: SyncLinkDriver.Joiner? = null

    private suspend fun whelkServer(): ServerConfig? =
        container.servers.all().firstOrNull { it.kind == ServerKind.WHELK_DAEMON }

    private fun driver(server: ServerConfig) = SyncLinkDriver(SyncClient(container.secrets), server)

    fun startShow() {
        _phase.value = SyncLinkPhase.Working
        viewModelScope.launch {
            runFlow {
                val server = whelkServer() ?: return@runFlow SyncLinkPhase.Failed(SyncLinkPhase.Reason.NO_SERVER)
                if (SyncKey.load(container.appContext) == null) {
                    return@runFlow SyncLinkPhase.Failed(SyncLinkPhase.Reason.NO_KEY)
                }
                val driver = driver(server)
                val open = driver.holderOffer()
                holder = open
                _phase.value = SyncLinkPhase.ShowId(open.id)
                val code = driver.holderCode(open)
                SyncLinkPhase.HolderConfirm(code)
            }
        }
    }

    fun confirmHolder() {
        val open = holder ?: return
        _phase.value = SyncLinkPhase.Working
        viewModelScope.launch {
            runFlow {
                val server = whelkServer() ?: return@runFlow SyncLinkPhase.Failed(SyncLinkPhase.Reason.NO_SERVER)
                val key =
                    SyncKey.load(container.appContext)
                        ?: return@runFlow SyncLinkPhase.Failed(SyncLinkPhase.Reason.NO_KEY)
                driver(server).holderDeliver(open, key)
                SyncLinkPhase.Done
            }
        }
    }

    fun chooseEnter() {
        _phase.value = SyncLinkPhase.EnterId
    }

    fun beginJoin(id: String) {
        val trimmed = LinkId.normalize(id) ?: return
        _phase.value = SyncLinkPhase.Working
        viewModelScope.launch {
            runFlow {
                val server = whelkServer() ?: return@runFlow SyncLinkPhase.Failed(SyncLinkPhase.Reason.NO_SERVER)
                val driver = driver(server)
                val open = driver.joinerBegin(trimmed)
                joiner = open
                val code = driver.joinerCode(open)
                SyncLinkPhase.JoinerConfirm(code)
            }
        }
    }

    fun confirmJoiner() {
        val open = joiner ?: return
        _phase.value = SyncLinkPhase.Working
        viewModelScope.launch {
            runFlow {
                val server = whelkServer() ?: return@runFlow SyncLinkPhase.Failed(SyncLinkPhase.Reason.NO_SERVER)
                val key = driver(server).joinerReceive(open)
                SyncKey.save(container.appContext, key)
                container.settings.setSyncEnabled(true)
                SyncLinkPhase.Done
            }
        }
    }

    fun reset() {
        holder?.close()
        joiner?.close()
        holder = null
        joiner = null
        _phase.value = SyncLinkPhase.Choose
    }

    private inline fun runFlow(block: () -> SyncLinkPhase) {
        _phase.value =
            try {
                block()
            } catch (failure: SyncLinkFailure) {
                when (failure.reason) {
                    SyncLinkFailure.Reason.CRYPTO -> SyncLinkPhase.Failed(SyncLinkPhase.Reason.CRYPTO)
                    SyncLinkFailure.Reason.OUT_OF_ORDER ->
                        SyncLinkPhase.Failed(SyncLinkPhase.Reason.OUT_OF_ORDER)
                    SyncLinkFailure.Reason.TIMED_OUT -> SyncLinkPhase.Failed(SyncLinkPhase.Reason.TIMED_OUT)
                }
            } catch (_: AdapterException) {
                SyncLinkPhase.Failed(SyncLinkPhase.Reason.TRANSPORT)
            }
    }

    override fun onCleared() {
        holder?.close()
        joiner?.close()
    }
}
