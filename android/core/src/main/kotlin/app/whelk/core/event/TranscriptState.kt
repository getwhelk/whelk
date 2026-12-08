package app.whelk.core.event

import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonClassDiscriminator
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonEncoder
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

@Serializable
data class TranscriptState(
    val messages: List<TranscriptMessage> = emptyList(),
    val boundaries: List<TranscriptBoundary> = emptyList(),
    @SerialName("turn_error") val turnError: SessionError? = null,
    @SerialName("pending_permission") val pendingPermission: PermissionRequest? = null,
    @SerialName("queued_prompts") val queuedPrompts: List<QueuedPrompt> = emptyList(),
    val phase: SessionPhase = SessionPhase.Idle,
    val councils: List<CouncilView> = emptyList(),
) {
    val isStreaming: Boolean
        get() =
            when (phase) {
                is SessionPhase.Streaming -> true
                is SessionPhase.AwaitingApproval ->
                    messages.lastOrNull()?.let { it.role == Role.ASSISTANT } ?: false
                else -> false
            }

    val turnRunning: Boolean
        get() = isStreaming || phase is SessionPhase.Accepted

    val totalUsage: TokenUsage
        get() {
            var prompt = 0L
            var completion = 0L
            for (message in messages) {
                message.usage?.let {
                    prompt += it.promptTokens ?: 0
                    completion += it.completionTokens ?: 0
                }
            }
            return TokenUsage(prompt, completion, prompt + completion)
        }
}

@Serializable
data class CouncilSeat(
    val server: String,
    val model: String,
    val exposure: String? = null,
)

@Serializable
data class CouncilColumn(
    val server: String,
    @SerialName("message_id") val messageId: String,
)

@Serializable
data class CouncilRanking(
    val ranker: String,
    val ranked: List<String> = emptyList(),
)

@Serializable
data class CouncilView(
    @SerialName("council_id") val councilId: String,
    val seats: List<CouncilSeat> = emptyList(),
    val chairman: String? = null,
    val opinions: List<CouncilColumn> = emptyList(),
    val rankings: List<CouncilRanking> = emptyList(),
    val synthesis: String? = null,
    val reviewed: Boolean = false,
    val done: Boolean = false,
)

@Serializable
data class TranscriptMessage(
    val id: String,
    val role: Role,
    val model: String? = null,
    val server: String? = null,
    val supersedes: String? = null,
    val segments: List<Segment> = emptyList(),
    @SerialName("stop_reason") val stopReason: StopReason? = null,
    val usage: TokenUsage? = null,
    val error: SessionError? = null,
    @SerialName("started_at_ms") val startedAtMs: Long? = null,
    @SerialName("first_delta_at_ms") val firstDeltaAtMs: Long? = null,
    @SerialName("ended_at_ms") val endedAtMs: Long? = null,
    @SerialName("output_tokens") val outputTokens: UInt? = null,
    val mentions: List<ContextSnapshot> = emptyList(),
) {
    val isStreaming: Boolean get() = stopReason == null && error == null

    val text: String
        get() = segments.filterIsInstance<Segment.Text>().joinToString("") { it.text }

    val reasoningText: String
        get() = segments.filterIsInstance<Segment.Reasoning>().joinToString("") { it.text }

    val toolCalls: List<ToolCallView>
        get() = segments.filterIsInstance<Segment.Tool>().map { it.view }
}

@Serializable
data class ToolCallView(
    val id: String,
    val name: String,
    val arguments: String = "",
    val status: ToolCallStatus? = null,
    val result: String? = null,
    val parts: List<ToolResultPart> = emptyList(),
    @SerialName("model_view") val modelView: ModelView? = null,
    val source: ToolSource? = null,
    @SerialName("live_output") val liveOutput: String = "",
    val children: List<ChildSessionView> = emptyList(),
)

@Serializable
data class ChildSessionView(
    @SerialName("session_id") val sessionId: String,
    val prompt: String,
    val tools: List<String> = emptyList(),
    val status: ToolCallStatus? = null,
    val answer: String? = null,
    val waiting: Boolean = false,
)

@Serializable
data class TranscriptBoundary(
    val armed: Boolean,
    val harness: String? = null,
    val host: String? = null,
    val workspace: String? = null,
    @SerialName("session_id") val sessionId: String? = null,
    @SerialName("seeded_from_transcript") val seededFromTranscript: Boolean = false,
    @SerialName("after_message_count") val afterMessageCount: Long = 0,
)

@Serializable
data class QueuedPrompt(
    val id: String,
    val text: String,
    val reason: QueueReason,
    @SerialName("not_before") val notBefore: Long? = null,
    val state: QueuedPromptState = QueuedPromptState.QUEUED,
) {
    val isFollowUp: Boolean get() = reason == QueueReason.FOLLOW_UP
}

@Serializable
enum class QueuedPromptState {
    @SerialName("queued")
    QUEUED,

    @SerialName("delivered")
    DELIVERED,

    @SerialName("failed")
    FAILED,
}

@Serializable
data class SegmentAppend(
    val message: Int,
    val extend: String,
    val segments: List<Segment>,
) {
    fun applyTo(target: TranscriptMessage): TranscriptMessage =
        target.copy(
            segments =
                extended(target.segments) + segments,
        )

    private fun extended(existing: List<Segment>): List<Segment> {
        if (extend.isEmpty()) return existing
        val grown =
            when (val last = existing.lastOrNull()) {
                is Segment.Text -> Segment.Text(last.text + extend)
                is Segment.Reasoning -> Segment.Reasoning(last.text + extend)
                else -> return existing
            }
        return existing.dropLast(1) + grown
    }
}

@Serializable(with = SegmentSerializer::class)
sealed interface Segment {
    data class Text(
        val text: String,
    ) : Segment

    data class Reasoning(
        val text: String,
    ) : Segment

    data class Tool(
        val view: ToolCallView,
    ) : Segment
}

object SegmentSerializer : KSerializer<Segment> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("Segment")

    override fun deserialize(decoder: Decoder): Segment {
        val input = decoder as? JsonDecoder ?: error("Segment is JSON-only")
        val obj = input.decodeJsonElement().jsonObject
        obj["Text"]?.let { return Segment.Text(it.jsonPrimitive.contentOrNull.orEmpty()) }
        obj["Reasoning"]?.let { return Segment.Reasoning(it.jsonPrimitive.contentOrNull.orEmpty()) }
        obj["ToolCall"]?.let {
            return Segment.Tool(input.json.decodeFromJsonElement(ToolCallView.serializer(), it))
        }
        throw MissingFieldException("Text|Reasoning|ToolCall")
    }

    override fun serialize(
        encoder: Encoder,
        value: Segment,
    ) {
        val output = encoder as? JsonEncoder ?: error("Segment is JSON-only")
        val obj =
            when (value) {
                is Segment.Text -> JsonObject(mapOf("Text" to JsonPrimitive(value.text)))
                is Segment.Reasoning -> JsonObject(mapOf("Reasoning" to JsonPrimitive(value.text)))
                is Segment.Tool ->
                    JsonObject(
                        mapOf(
                            "ToolCall" to
                                output.json.encodeToJsonElement(
                                    ToolCallView.serializer(),
                                    value.view,
                                ),
                        ),
                    )
            }
        output.encodeJsonElement(obj)
    }
}

@Serializable
@JsonClassDiscriminator("state")
sealed class SessionPhase {
    @Serializable
    @SerialName("idle")
    data object Idle : SessionPhase()

    @Serializable
    @SerialName("accepted")
    data class Accepted(
        val model: String? = null,
    ) : SessionPhase()

    @Serializable
    @SerialName("streaming")
    data object Streaming : SessionPhase()

    @Serializable
    @SerialName("awaiting_approval")
    data object AwaitingApproval : SessionPhase()

    @Serializable
    @SerialName("failed")
    data object Failed : SessionPhase()

    val isRunning: Boolean get() = this is Accepted || this is Streaming || this is AwaitingApproval

    val isIdle: Boolean get() = this is Idle

    val isStreaming: Boolean get() = this is Streaming

    val awaitsApproval: Boolean get() = this is AwaitingApproval

    val acceptedModel: String? get() = (this as? Accepted)?.model
}
