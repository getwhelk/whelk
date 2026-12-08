package app.whelk.core.adapter

import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import kotlinx.coroutines.flow.Flow
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import uniffi.whelk_core.ReasoningEffort
import java.util.UUID

@Serializable
data class MessageAttachment(
    val id: String = UUID.randomUUID().toString(),
    val kind: Kind,
    @SerialName("mime_type") val mimeType: String,
    val filename: String? = null,
    val base64: String,
) {
    @Serializable
    enum class Kind(
        val wire: String,
    ) {
        @SerialName("image")
        IMAGE("image"),

        @SerialName("pdf")
        PDF("pdf"),

        @SerialName("text")
        TEXT("text"),
        ;

        val isImagePart: Boolean get() = this == IMAGE
    }

    val dataUrl: String get() = "data:$mimeType;base64,$base64"
}

data class ChatMessage(
    val role: Role,
    val content: String,
    val attachments: List<MessageAttachment> = emptyList(),
)

data class ChatRequest(
    val model: String,
    val messages: List<ChatMessage>,
    val systemPrompt: String? = null,
    val temperature: Double? = null,
    val maxTokens: Int? = null,
    val reasoningEffort: ReasoningEffort? = null,
    val assistantMessageId: String = UUID.randomUUID().toString(),
)

@Serializable
data class ModelInfo(
    val id: String,
    @SerialName("owned_by") val ownedBy: String? = null,
    @SerialName("whelk_exposure") val exposure: ModelExposure? = null,
    val reasoning: Boolean = false,
) {
    val resolvedExposure: ModelExposure get() = exposure ?: ModelExposure.UNSTATED
}

@Serializable
enum class ModelExposure {
    @SerialName("local")
    LOCAL,

    @SerialName("cloud")
    CLOUD,
    ;

    companion object {
        val UNSTATED = LOCAL
    }
}

enum class TransportStatus { WAITING_FOR_CONNECTIVITY, STREAMING, QUEUED, RECONNECTING }

interface InferenceAdapter {
    fun stream(request: ChatRequest): Flow<SessionEvent>

    suspend fun models(): List<ModelInfo>
}
