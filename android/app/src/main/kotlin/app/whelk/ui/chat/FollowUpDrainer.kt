package app.whelk.ui.chat

import android.app.Application
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import app.whelk.core.storage.ConversationStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.ConcurrentHashMap

class FollowUpDrainer(
    private val application: Application,
    private val conversations: ConversationStore,
) {
    private val claims = ConcurrentHashMap.newKeySet<String>()
    private val stores = ConcurrentHashMap<String, ViewModelStore>()
    private val main = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    fun claim(conversationId: String): Boolean = claims.add(conversationId)

    fun release(conversationId: String) {
        claims.remove(conversationId)
    }

    fun drain(conversationId: String) {
        main.launch {
            val waiting =
                withContext(Dispatchers.IO) {
                    runCatching { conversations.liveTranscript(conversationId).now() }.getOrNull()
                }?.queuedPrompts?.any { it.isFollowUp } == true
            if (!waiting) return@launch
            val store = stores.getOrPut(conversationId) { ViewModelStore() }
            val factory = viewModelFactory { initializer { ChatViewModel(application, conversationId) } }
            ViewModelProvider.create(store, factory)[ChatViewModel::class].drainFollowUps()
        }
    }

    fun drainAll() {
        main.launch {
            withContext(Dispatchers.IO) { conversations.conversationsWithQueuedPrompts() }.forEach(::drain)
        }
    }
}
