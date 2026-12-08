@file:OptIn(ExperimentalSerializationApi::class)

package app.whelk.core.event

import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonEncoder
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

val WhelkJson: Json =
    Json {
        ignoreUnknownKeys = true
        explicitNulls = false
        encodeDefaults = false
        coerceInputValues = true
    }

@Serializable
enum class Role {
    @SerialName("user")
    USER,

    @SerialName("assistant")
    ASSISTANT,

    @SerialName("system")
    SYSTEM,

    @SerialName("tool")
    TOOL,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
enum class Channel {
    @SerialName("text")
    TEXT,

    @SerialName("reasoning")
    REASONING,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
enum class StopReason {
    @SerialName("natural")
    NATURAL,

    @SerialName("length")
    LENGTH,

    @SerialName("tool_use")
    TOOL_USE,

    @SerialName("cancelled")
    CANCELLED,

    @SerialName("error")
    ERROR,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
enum class ToolCallStatus {
    @SerialName("completed")
    COMPLETED,

    @SerialName("failed")
    FAILED,

    @SerialName("cancelled")
    CANCELLED,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
enum class PermissionOptionKind {
    @SerialName("allow")
    ALLOW,

    @SerialName("allow_always")
    ALLOW_ALWAYS,

    @SerialName("deny")
    DENY,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
enum class ErrorCode {
    @SerialName("network")
    NETWORK,

    @SerialName("auth")
    AUTH,

    @SerialName("server")
    SERVER,

    @SerialName("decode")
    DECODE,

    @SerialName("cancelled")
    CANCELLED,

    @SerialName("rate_limited")
    RATE_LIMITED,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
enum class AnchorKind {
    @SerialName("browser_action")
    BROWSER_ACTION,

    @SerialName("send_or_pay")
    SEND_OR_PAY,

    @SerialName("calendar_hold")
    CALENDAR_HOLD,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
data class AnchorField(
    val label: String,
    val value: String,
)

@Serializable
data class ApprovalAnchor(
    @EncodeDefault
    val kind: AnchorKind = AnchorKind.UNKNOWN,
    val summary: String,
    val fields: List<AnchorField>? = null,
    val body: String? = null,
    val tentative: Boolean = false,
)

@Serializable
enum class ActionReversibility {
    @SerialName("read")
    READ,

    @SerialName("reversible_contained")
    REVERSIBLE_CONTAINED,

    @SerialName("reversible_wide")
    REVERSIBLE_WIDE,

    @SerialName("hard_to_reverse")
    HARD_TO_REVERSE,

    @SerialName("never")
    NEVER,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
enum class PermissionResolution {
    @SerialName("withdrawn")
    WITHDRAWN,

    @SerialName("answered_elsewhere")
    ANSWERED_ELSEWHERE,

    @SerialName("turn_ended")
    TURN_ENDED,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
enum class QueueReason {
    @SerialName("rate_limit")
    RATE_LIMIT,

    @SerialName("context_limit")
    CONTEXT_LIMIT,

    @SerialName("follow_up")
    FOLLOW_UP,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
enum class QueueOutcome {
    @SerialName("sent")
    SENT,

    @SerialName("cancelled")
    CANCELLED,

    @SerialName("failed")
    FAILED,

    @SerialName("delivered")
    DELIVERED,

    @SerialName("unknown")
    UNKNOWN,
}

@Serializable
data class TokenUsage(
    @SerialName("prompt_tokens") val promptTokens: Long? = null,
    @SerialName("completion_tokens") val completionTokens: Long? = null,
    @SerialName("total_tokens") val totalTokens: Long? = null,
)

@Serializable
data class ToolSource(
    @SerialName("connector_id") val connectorId: String,
    val badged: Boolean,
    val tier: String? = null,
)

@Serializable(with = ToolResultPartSerializer::class)
sealed interface ToolResultPart {
    data class Text(
        val text: String,
    ) : ToolResultPart

    data class Diff(
        val path: String,
        val diff: String,
    ) : ToolResultPart

    data class Terminal(
        val command: String? = null,
        val output: String,
        val exitCode: Int? = null,
    ) : ToolResultPart

    data class Image(
        val mediaType: String,
        val data: String,
    ) : ToolResultPart
}

object ToolResultPartSerializer : KSerializer<ToolResultPart> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("ToolResultPart")

    override fun deserialize(decoder: Decoder): ToolResultPart {
        val input = decoder as? JsonDecoder ?: error("ToolResultPart is JSON-only")
        val obj = input.decodeJsonElement().jsonObject

        fun str(key: String): String? = obj[key]?.jsonPrimitive?.contentOrNull
        return when (str("kind")) {
            "diff" ->
                ToolResultPart.Diff(
                    path = str("path") ?: throw MissingFieldException("path"),
                    diff = str("diff") ?: throw MissingFieldException("diff"),
                )

            "terminal" ->
                ToolResultPart.Terminal(
                    command = str("command"),
                    output = str("output") ?: throw MissingFieldException("output"),
                    exitCode = obj["exit_code"]?.jsonPrimitive?.contentOrNull?.toIntOrNull(),
                )

            "image" ->
                ToolResultPart.Image(
                    mediaType = str("media_type") ?: throw MissingFieldException("media_type"),
                    data = str("data") ?: throw MissingFieldException("data"),
                )

            else -> ToolResultPart.Text(text = str("text").orEmpty())
        }
    }

    override fun serialize(
        encoder: Encoder,
        value: ToolResultPart,
    ) {
        val output = encoder as? JsonEncoder ?: error("ToolResultPart is JSON-only")
        val obj =
            buildMap<String, JsonElement> {
                when (value) {
                    is ToolResultPart.Text -> {
                        put("kind", JsonPrimitive("text"))
                        put("text", JsonPrimitive(value.text))
                    }

                    is ToolResultPart.Diff -> {
                        put("kind", JsonPrimitive("diff"))
                        put("path", JsonPrimitive(value.path))
                        put("diff", JsonPrimitive(value.diff))
                    }

                    is ToolResultPart.Terminal -> {
                        put("kind", JsonPrimitive("terminal"))
                        value.command?.let { put("command", JsonPrimitive(it)) }
                        put("output", JsonPrimitive(value.output))
                        value.exitCode?.let { put("exit_code", JsonPrimitive(it)) }
                    }

                    is ToolResultPart.Image -> {
                        put("kind", JsonPrimitive("image"))
                        put("media_type", JsonPrimitive(value.mediaType))
                        put("data", JsonPrimitive(value.data))
                    }
                }
            }
        output.encodeJsonElement(JsonObject(obj))
    }
}

class MissingFieldException(
    field: String,
) : IllegalArgumentException("missing field `$field`")

@Serializable
data class PermissionOption(
    val id: String,
    val label: String,
    @EncodeDefault
    val kind: PermissionOptionKind = PermissionOptionKind.UNKNOWN,
)

@Serializable
data class AccessLabel(
    val label: String,
    val rank: Long,
)

private const val MAX_RANK = 4_294_967_295L

fun accessLabelOrNull(element: JsonElement): AccessLabel? {
    val fields = element as? JsonObject ?: return null
    val label =
        (fields["label"] as? JsonPrimitive)
            ?.takeIf { it.isString }
            ?.content
            ?.takeIf { it.isNotEmpty() } ?: return null
    val rank =
        (fields["rank"] as? JsonPrimitive)
            ?.takeIf { !it.isString }
            ?.content
            ?.toLongOrNull()
            ?.takeIf { it in 0..MAX_RANK } ?: return null
    return AccessLabel(label, rank)
}

object LenientAccessSerializer : KSerializer<AccessLabel?> {
    override val descriptor: SerialDescriptor = AccessLabel.serializer().nullable.descriptor

    override fun deserialize(decoder: Decoder): AccessLabel? =
        accessLabelOrNull((decoder as JsonDecoder).decodeJsonElement())

    override fun serialize(
        encoder: Encoder,
        value: AccessLabel?,
    ) {
        if (value == null) {
            encoder.encodeNull()
        } else {
            encoder.encodeSerializableValue(AccessLabel.serializer(), value)
        }
    }
}

@Serializable
data class MessageStart(
    @SerialName("message_id") val messageId: String,
    @EncodeDefault
    val role: Role = Role.UNKNOWN,
    val model: String? = null,
    val server: String? = null,
    val supersedes: String? = null,
    @Serializable(with = LenientAccessSerializer::class) val access: AccessLabel? = null,
)

@Serializable
data class MessageDelta(
    @SerialName("message_id") val messageId: String,
    @EncodeDefault
    val channel: Channel = Channel.UNKNOWN,
    val text: String,
    @SerialName("output_tokens") val outputTokens: UInt? = null,
)

@Serializable
data class MessageEnd(
    @SerialName("message_id") val messageId: String,
    @EncodeDefault @SerialName("stop_reason") val stopReason: StopReason = StopReason.UNKNOWN,
    val usage: TokenUsage? = null,
)

@Serializable
data class ToolCallStart(
    @SerialName("tool_call_id") val toolCallId: String,
    @SerialName("message_id") val messageId: String,
    val name: String,
    val source: ToolSource? = null,
    @Serializable(with = LenientAccessSerializer::class) val access: AccessLabel? = null,
)

@Serializable
data class ToolCallUpdate(
    @SerialName("tool_call_id") val toolCallId: String,
    @SerialName("arguments_fragment") val argumentsFragment: String,
)

@Serializable
data class ToolCallOutput(
    @SerialName("tool_call_id") val toolCallId: String,
    val text: String,
)

@Serializable
data class ToolCallEnd(
    @SerialName("tool_call_id") val toolCallId: String,
    @EncodeDefault
    val status: ToolCallStatus = ToolCallStatus.UNKNOWN,
    val result: String? = null,
    val parts: List<ToolResultPart>? = null,
    @SerialName("model_view") val modelView: ModelView? = null,
)

@Serializable
data class ModelView(
    val fields: List<String> = emptyList(),
    val file: String? = null,
    val redacted: List<Redacted> = emptyList(),
)

@Serializable
data class Redacted(
    val rule: String,
    val count: Int,
)

// One line of the model-view note: a section that is present, with its value.
// The client renders a caption and this value for each (WHK-1569). This is the
// shared logic the Linux model_view_lines also has.
sealed interface ModelViewLine {
    val value: String

    data class Fields(
        override val value: String,
    ) : ModelViewLine

    data class File(
        override val value: String,
    ) : ModelViewLine

    data class Redactions(
        override val value: String,
    ) : ModelViewLine
}

fun ModelView.modelViewLines(): List<ModelViewLine> {
    val lines = mutableListOf<ModelViewLine>()
    if (fields.isNotEmpty()) {
        lines += ModelViewLine.Fields(fields.joinToString(", "))
    }
    file?.let { lines += ModelViewLine.File(it) }
    if (redacted.isNotEmpty()) {
        lines += ModelViewLine.Redactions(redacted.joinToString(", ") { "${it.rule}: ${it.count}" })
    }
    return lines
}

@Serializable
data class ChildSessionStart(
    @SerialName("tool_call_id") val toolCallId: String,
    @SerialName("session_id") val sessionId: String,
    val prompt: String,
    val tools: List<String> = emptyList(),
)

@Serializable
data class ChildSessionEnd(
    @SerialName("session_id") val sessionId: String,
    @EncodeDefault
    val status: ToolCallStatus = ToolCallStatus.UNKNOWN,
    val answer: String? = null,
)

@Serializable
data class ChildSessionWaiting(
    @SerialName("session_id") val sessionId: String,
    val waiting: Boolean,
)

@Serializable
data class PermissionRequest(
    @SerialName("request_id") val requestId: String,
    @SerialName("tool_call_id") val toolCallId: String? = null,
    val title: String,
    val detail: String? = null,
    val options: List<PermissionOption>,
    val kind: String? = null,
    val patterns: List<String>? = null,
    @SerialName("always_scope") val alwaysScope: List<String>? = null,
    @SerialName("working_directory") val workingDirectory: String? = null,
    val agent: String? = null,
    val reversibility: ActionReversibility? = null,
    val anchor: ApprovalAnchor? = null,
)

@Serializable
data class PermissionResolved(
    @SerialName("request_id") val requestId: String,
    @EncodeDefault
    val resolution: PermissionResolution = PermissionResolution.UNKNOWN,
)

@Serializable
data class SessionError(
    @EncodeDefault
    val code: ErrorCode = ErrorCode.UNKNOWN,
    val message: String,
    val underlying: String? = null,
    @SerialName("message_id") val messageId: String? = null,
    @SerialName("retry_after") val retryAfter: Long? = null,
    @SerialName("message_key") val messageKey: ErrorReason? = null,
    @SerialName("message_args") val messageArgs: Map<String, String>? = null,
)

@Serializable(with = ErrorReasonSerializer::class)
enum class ErrorReason(
    val wire: String,
) {
    INVALID_BASE_URL("invalid_base_url"),
    API_KEY_REJECTED("api_key_rejected"),
    NO_CHAT_ENDPOINT("no_chat_endpoint"),
    SERVER_ERROR_STATUS("server_error_status"),
    MODEL_SLOW_TO_RESPOND("model_slow_to_respond"),
    CONNECTION_DROPPED("connection_dropped"),
    TRANSPORT_SECURITY_BLOCKED("transport_security_blocked"),
    SERVER_UNREACHABLE("server_unreachable"),
    NOT_A_CHAT_STREAM("not_a_chat_stream"),
    FRAME_TOO_LARGE("frame_too_large"),
    NO_NETWORK_PATH("no_network_path"),
    CLEARTEXT_TO_PUBLIC_HOST("cleartext_to_public_host"),
    AMBIGUOUS_HOST_LITERAL("ambiguous_host_literal"),
    AGENT_REFUSED("agent_refused"),
    AGENT_UNKNOWN_HOST("agent_unknown_host"),
    AGENT_TIMED_OUT("agent_timed_out"),
    AGENT_NO_NETWORK("agent_no_network"),
    PROTOCOL_HUB_BEHIND("protocol_hub_behind"),
    PROTOCOL_HUB_UNKNOWN_VERSION("protocol_hub_unknown_version"),
    PROTOCOL_CLIENT_BEHIND("protocol_client_behind"),
    RATE_LIMITED("rate_limited"),
    RATE_LIMITED_UNTIL("rate_limited_until"),
    TURN_CUT_OFF("turn_cut_off"),
    TURN_NEVER_STARTED("turn_never_started"),

    STREAM_UNREADABLE("stream_unreadable"),

    ON_DEVICE_INTERRUPTED("on_device_interrupted"),

    ON_DEVICE_UNAVAILABLE("on_device_unavailable"),

    NO_SERVER("no_server"),
    ON_DEVICE_NOT_DOWNLOADED("on_device_not_downloaded"),
    ON_DEVICE_TOO_LONG("on_device_too_long"),

    AGENT_REPORTED_ERROR("agent_reported_error"),

    AGENT_SERVER_REPORTED_ERROR("agent_server_reported_error"),

    CLOUD_MODEL_REPORTED_ERROR("cloud_model_reported_error"),

    AGENT_ANSWERED_WITHOUT_SESSION("agent_answered_without_session"),

    SERVER_FAILED_UNCLASSIFIED("server_failed_unclassified"),

    CLOUD_FAILED_UNCLASSIFIED("cloud_failed_unclassified"),

    AGENT_FAILED_UNCLASSIFIED("agent_failed_unclassified"),

    SERVER_SAID("server_said"),

    SEAT_REQUIRED("seat_required"),
    SERVER_ANSWER_UNREADABLE("server_answer_unreadable"),

    ARMED_TAIL_STOPPED("armed_tail_stopped"),
    ANSWER_GONE("answer_gone"),
    UPSTREAM_RETRYING("upstream_retrying"),
    AGENT_SEND_FAILED("agent_send_failed"),
    AGENT_ANSWER_FAILED("agent_answer_failed"),
    AGENT_MISSING_BACKEND("agent_missing_backend"),
    RECORD_WRITE_REFUSED("record_write_refused"),
    SSH_UNREACHABLE("ssh_unreachable"),
    SSH_KEY_REJECTED("ssh_key_rejected"),
    SSH_HOST_KEY_CHANGED("ssh_host_key_changed"),
    PI_LAUNCH_FAILED("pi_launch_failed"),
    SSH_CONNECTION_DROPPED("ssh_connection_dropped"),

    NO_MODEL_KNOWN("no_model_known"),

    CONNECTOR_OFF("connector_off"),

    UNKNOWN("unknown"),
    ;

    companion object {
        fun of(wire: String): ErrorReason = entries.firstOrNull { it.wire == wire } ?: UNKNOWN
    }
}

object ErrorReasonSerializer : KSerializer<ErrorReason> {
    override val descriptor: SerialDescriptor = String.serializer().descriptor

    override fun serialize(
        encoder: Encoder,
        value: ErrorReason,
    ) = encoder.encodeString(value.wire)

    override fun deserialize(decoder: Decoder): ErrorReason = ErrorReason.of(decoder.decodeString())
}

@Serializable
data class PromptQueued(
    @SerialName("queue_id") val queueId: String,
    val text: String,
    @EncodeDefault
    val reason: QueueReason = QueueReason.UNKNOWN,
    @SerialName("not_before") val notBefore: Long? = null,
)

@Serializable
data class TurnAccepted(
    val model: String? = null,
)

@Serializable
data class SnapshotFile(
    val path: String,
    val bytes: Long,
    val truncated: Boolean,
)

@Serializable(with = SnapshotLimitSerializer::class)
enum class SnapshotLimit(
    val wire: String,
) {
    NONE("none"),

    BYTES("bytes"),

    FILES("files"),

    BINARY("binary"),

    EXCLUDED("excluded"),

    UNKNOWN("unknown"),
}

object SnapshotLimitSerializer : KSerializer<SnapshotLimit> {
    override val descriptor: SerialDescriptor = String.serializer().descriptor

    override fun serialize(
        encoder: Encoder,
        value: SnapshotLimit,
    ) = encoder.encodeString(value.wire)

    override fun deserialize(decoder: Decoder): SnapshotLimit {
        val raw = decoder.decodeString()
        return SnapshotLimit.entries.firstOrNull { it.wire == raw } ?: SnapshotLimit.UNKNOWN
    }
}

@Serializable
enum class VerdictKind(
    val wire: String,
) {
    @SerialName("accept")
    ACCEPT("accept"),

    @SerialName("reject")
    REJECT("reject"),

    @SerialName("corrected")
    CORRECTED("corrected"),

    @SerialName("unknown")
    UNKNOWN("unknown"),
}

@Serializable
data class Verdict(
    @SerialName("message_id") val messageId: String,
    @SerialName("tool_call_id") val toolCallId: String? = null,
    @EncodeDefault
    val verdict: VerdictKind = VerdictKind.UNKNOWN,
    val correction: String? = null,
    val prompt: String? = null,
    val approver: String? = null,
    val model: String? = null,
    val route: String? = null,
    val sources: List<String> = emptyList(),
)

@Serializable
data class CardEdit(
    @SerialName("card_id") val cardId: String,
    val item: Int,
    val value: String,
)

@Serializable
data class HunkReverted(
    val path: String,
    val header: String,
)

@Serializable
data class CouncilStart(
    @SerialName("council_id") val councilId: String,
    val seats: List<CouncilSeat> = emptyList(),
    val review: Boolean = false,
    val chairman: String? = null,
)

@Serializable
data class CouncilReview(
    @SerialName("council_id") val councilId: String,
    val rankings: List<CouncilRanking> = emptyList(),
)

@Serializable
data class CouncilEnd(
    @SerialName("council_id") val councilId: String,
)

@Serializable
data class ContextSnapshot(
    @SerialName("message_id") val messageId: String,
    val mention: String,
    val root: String? = null,
    val text: String,
    val files: List<SnapshotFile>,
    val limit: SnapshotLimit = SnapshotLimit.NONE,
    @Serializable(with = LenientAccessSerializer::class) val access: AccessLabel? = null,
)

@Serializable
data class PromptDequeued(
    @SerialName("queue_id") val queueId: String,
    @EncodeDefault
    val outcome: QueueOutcome = QueueOutcome.UNKNOWN,
)

@Serializable
data class AgentBoundary(
    val armed: Boolean,
    val harness: String? = null,
    val host: String? = null,
    val workspace: String? = null,
    @SerialName("session_id") val sessionId: String? = null,
    @SerialName("seeded_from_transcript") val seededFromTranscript: Boolean,
)

@Serializable(with = SessionEventSerializer::class)
sealed interface SessionEvent {
    data class Start(
        val payload: MessageStart,
    ) : SessionEvent

    data class Delta(
        val payload: MessageDelta,
    ) : SessionEvent

    data class End(
        val payload: MessageEnd,
    ) : SessionEvent

    data class ToolStart(
        val payload: ToolCallStart,
    ) : SessionEvent

    data class ToolUpdate(
        val payload: ToolCallUpdate,
    ) : SessionEvent

    data class ToolOutput(
        val payload: ToolCallOutput,
    ) : SessionEvent

    data class ToolEnd(
        val payload: ToolCallEnd,
    ) : SessionEvent

    data class ChildStart(
        val payload: ChildSessionStart,
    ) : SessionEvent

    data class ChildEnd(
        val payload: ChildSessionEnd,
    ) : SessionEvent

    data class ChildWaiting(
        val payload: ChildSessionWaiting,
    ) : SessionEvent

    data class Permission(
        val payload: PermissionRequest,
    ) : SessionEvent

    data class PermissionEnd(
        val payload: PermissionResolved,
    ) : SessionEvent

    data class Failure(
        val payload: SessionError,
    ) : SessionEvent

    data object Done : SessionEvent

    data class Boundary(
        val payload: AgentBoundary,
    ) : SessionEvent

    data class Queued(
        val payload: PromptQueued,
    ) : SessionEvent

    data class Dequeued(
        val payload: PromptDequeued,
    ) : SessionEvent

    @Serializable
    data class Accepted(
        val payload: TurnAccepted,
    ) : SessionEvent

    @Serializable
    data class Mention(
        val payload: ContextSnapshot,
    ) : SessionEvent

    @Serializable
    data class Judged(
        val payload: Verdict,
    ) : SessionEvent

    @Serializable
    data class Edited(
        val payload: CardEdit,
    ) : SessionEvent

    @Serializable
    data class HunkRevert(
        val payload: HunkReverted,
    ) : SessionEvent

    @Serializable
    data class CouncilOpen(
        val payload: CouncilStart,
    ) : SessionEvent

    @Serializable
    data class CouncilRank(
        val payload: CouncilReview,
    ) : SessionEvent

    @Serializable
    data class CouncilClose(
        val payload: CouncilEnd,
    ) : SessionEvent

    data class Unrecognized(
        val tag: String,
        val raw: JsonObject = JsonObject(mapOf("type" to JsonPrimitive(tag))),
    ) : SessionEvent

    val typeTag: String
        get() =
            when (this) {
                is Start -> "message_start"
                is Delta -> "message_delta"
                is End -> "message_end"
                is ToolStart -> "tool_call_start"
                is ToolUpdate -> "tool_call_update"
                is ToolOutput -> "tool_call_output"
                is ToolEnd -> "tool_call_end"
                is ChildStart -> "child_session_start"
                is ChildEnd -> "child_session_end"
                is ChildWaiting -> "child_session_waiting"
                is Permission -> "permission_request"
                is PermissionEnd -> "permission_resolved"
                is Failure -> "error"
                is Done -> "done"
                is Boundary -> "agent_boundary"
                is Queued -> "prompt_queued"
                is Dequeued -> "prompt_dequeued"
                is Accepted -> "turn_accepted"
                is Mention -> "context_snapshot"
                is Judged -> "verdict"
                is Edited -> "card_edit"
                is HunkRevert -> "hunk_reverted"
                is CouncilOpen -> "council_start"
                is CouncilRank -> "council_review"
                is CouncilClose -> "council_end"
                is Unrecognized -> tag
            }
}

object SessionEventSerializer : KSerializer<SessionEvent> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("SessionEvent")

    override fun deserialize(decoder: Decoder): SessionEvent {
        val input = decoder as? JsonDecoder ?: error("SessionEvent is JSON-only")
        val obj = input.decodeJsonElement().jsonObject
        val tag =
            obj["type"]?.jsonPrimitive?.contentOrNull
                ?: throw MissingFieldException("type")

        fun <T> payload(serializer: KSerializer<T>): T = input.json.decodeFromJsonElement(serializer, obj)

        return when (tag) {
            "message_start" -> SessionEvent.Start(payload(MessageStart.serializer()))
            "message_delta" -> SessionEvent.Delta(payload(MessageDelta.serializer()))
            "message_end" -> SessionEvent.End(payload(MessageEnd.serializer()))
            "tool_call_start" -> SessionEvent.ToolStart(payload(ToolCallStart.serializer()))
            "tool_call_update" -> SessionEvent.ToolUpdate(payload(ToolCallUpdate.serializer()))
            "tool_call_output" -> SessionEvent.ToolOutput(payload(ToolCallOutput.serializer()))
            "tool_call_end" -> SessionEvent.ToolEnd(payload(ToolCallEnd.serializer()))
            "child_session_start" -> SessionEvent.ChildStart(payload(ChildSessionStart.serializer()))
            "child_session_end" -> SessionEvent.ChildEnd(payload(ChildSessionEnd.serializer()))
            "child_session_waiting" -> SessionEvent.ChildWaiting(payload(ChildSessionWaiting.serializer()))
            "permission_request" -> SessionEvent.Permission(payload(PermissionRequest.serializer()))
            "permission_resolved" -> SessionEvent.PermissionEnd(payload(PermissionResolved.serializer()))
            "error" -> SessionEvent.Failure(payload(SessionError.serializer()))
            "done" -> SessionEvent.Done
            "agent_boundary" -> SessionEvent.Boundary(payload(AgentBoundary.serializer()))
            "prompt_queued" -> SessionEvent.Queued(payload(PromptQueued.serializer()))
            "prompt_dequeued" -> SessionEvent.Dequeued(payload(PromptDequeued.serializer()))
            "turn_accepted" -> SessionEvent.Accepted(payload(TurnAccepted.serializer()))
            "context_snapshot" ->
                SessionEvent.Mention(payload(ContextSnapshot.serializer()))
            "verdict" -> SessionEvent.Judged(payload(Verdict.serializer()))
            "card_edit" -> SessionEvent.Edited(payload(CardEdit.serializer()))
            "hunk_reverted" -> SessionEvent.HunkRevert(payload(HunkReverted.serializer()))
            "council_start" -> SessionEvent.CouncilOpen(payload(CouncilStart.serializer()))
            "council_review" -> SessionEvent.CouncilRank(payload(CouncilReview.serializer()))
            "council_end" -> SessionEvent.CouncilClose(payload(CouncilEnd.serializer()))
            else -> SessionEvent.Unrecognized(tag, obj)
        }
    }

    override fun serialize(
        encoder: Encoder,
        value: SessionEvent,
    ) {
        val output = encoder as? JsonEncoder ?: error("SessionEvent is JSON-only")

        fun <T> obj(
            serializer: KSerializer<T>,
            payload: T,
        ): JsonObject = output.json.encodeToJsonElement(serializer, payload).jsonObject

        if (value is SessionEvent.Unrecognized) {
            output.encodeJsonElement(value.raw)
            return
        }

        val body: JsonObject =
            when (value) {
                is SessionEvent.Start -> obj(MessageStart.serializer(), value.payload)
                is SessionEvent.Delta -> obj(MessageDelta.serializer(), value.payload)
                is SessionEvent.End -> obj(MessageEnd.serializer(), value.payload)
                is SessionEvent.ToolStart -> obj(ToolCallStart.serializer(), value.payload)
                is SessionEvent.ToolUpdate -> obj(ToolCallUpdate.serializer(), value.payload)
                is SessionEvent.ToolOutput -> obj(ToolCallOutput.serializer(), value.payload)
                is SessionEvent.ToolEnd -> obj(ToolCallEnd.serializer(), value.payload)
                is SessionEvent.ChildStart -> obj(ChildSessionStart.serializer(), value.payload)
                is SessionEvent.ChildWaiting -> obj(ChildSessionWaiting.serializer(), value.payload)
                is SessionEvent.ChildEnd -> obj(ChildSessionEnd.serializer(), value.payload)
                is SessionEvent.Permission -> obj(PermissionRequest.serializer(), value.payload)
                is SessionEvent.PermissionEnd -> obj(PermissionResolved.serializer(), value.payload)
                is SessionEvent.Failure -> obj(SessionError.serializer(), value.payload)
                is SessionEvent.Boundary -> obj(AgentBoundary.serializer(), value.payload)
                is SessionEvent.Queued -> obj(PromptQueued.serializer(), value.payload)
                is SessionEvent.Dequeued -> obj(PromptDequeued.serializer(), value.payload)
                is SessionEvent.Accepted -> obj(TurnAccepted.serializer(), value.payload)
                is SessionEvent.Mention -> obj(ContextSnapshot.serializer(), value.payload)
                is SessionEvent.Judged -> obj(Verdict.serializer(), value.payload)
                is SessionEvent.Edited -> obj(CardEdit.serializer(), value.payload)
                is SessionEvent.HunkRevert -> obj(HunkReverted.serializer(), value.payload)
                is SessionEvent.CouncilOpen -> obj(CouncilStart.serializer(), value.payload)
                is SessionEvent.CouncilRank -> obj(CouncilReview.serializer(), value.payload)
                is SessionEvent.CouncilClose -> obj(CouncilEnd.serializer(), value.payload)
                is SessionEvent.Done -> JsonObject(emptyMap())
                is SessionEvent.Unrecognized -> JsonObject(emptyMap())
            }
        output.encodeJsonElement(JsonObject(body + ("type" to JsonPrimitive(value.typeTag))))
    }
}
