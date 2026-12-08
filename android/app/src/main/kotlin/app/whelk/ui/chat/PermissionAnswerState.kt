package app.whelk.ui.chat

import app.whelk.core.event.PermissionOption
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

internal class PermissionAnswerState {
    private val committedState = MutableStateFlow<PermissionOption?>(null)
    val committed: StateFlow<PermissionOption?> = committedState.asStateFlow()

    fun commit(option: PermissionOption): Boolean {
        if (committedState.value != null) return false
        committedState.value = option
        return true
    }

    fun restore() {
        committedState.value = null
    }
}
