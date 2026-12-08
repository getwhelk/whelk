package app.whelk.core.ondevice

import app.whelk.core.adapter.ChatRequest
import app.whelk.core.adapter.InferenceAdapter
import app.whelk.core.adapter.ModelInfo
import app.whelk.core.event.SessionEvent
import kotlinx.coroutines.flow.Flow

class OnDeviceAdapter(
    private val engine: OnDeviceEngine,
) : InferenceAdapter {
    override fun stream(request: ChatRequest): Flow<SessionEvent> = engine.stream(request)

    override suspend fun models(): List<ModelInfo> =
        listOf(ModelInfo(id = engine.modelId, ownedBy = engine.displayName))
}
