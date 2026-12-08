package app.whelk.ui.chat

import app.whelk.core.storage.ServerConfig
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

internal object MoveOffer {
    private val dismissedState = MutableStateFlow(false)
    val dismissed: StateFlow<Boolean> = dismissedState.asStateFlow()

    fun dismiss() {
        dismissedState.value = true
    }

    fun reset() {
        dismissedState.value = false
    }

    fun shows(
        answeredByCloud: Boolean,
        servers: List<ServerConfig>,
        dismissed: Boolean,
    ): Boolean = answeredByCloud && !dismissed && servers.none { !it.kind.isCloud }
}
