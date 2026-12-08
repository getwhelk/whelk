package app.whelk.models

import app.whelk.core.adapter.AdapterError
import app.whelk.core.event.WhelkJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull

data class TraceTokens(
    val promptTokens: Long,
    val completionTokens: Long,
    val totalTokens: Long,
)

data class TraceToolCall(
    val toolCallId: String,
    val name: String,
    val connector: String?,
    val durationMs: Long?,
    val status: String?,
    val rung: String?,
    val approvalRequested: Boolean,
)

data class TraceTurn(
    val messageId: String,
    val startedAtMs: Long,
    val endedAtMs: Long?,
    val model: String?,
    val server: String?,
    val stopReason: String?,
    val tokens: TraceTokens?,
    val toolCalls: List<TraceToolCall>,
    val errors: List<String>,
    val reverts: List<String>,
)

data class RunTrace(
    val sessionId: String,
    val turns: List<TraceTurn>,
)

class TraceClient(
    baseUrl: String,
    private val token: String?,
    private val transport: HttpTransport = UrlTransport,
) {
    private val root = baseUrl.trimEnd('/')

    fun trace(sessionId: String): RunTrace =
        TraceParser.parseTrace(send("GET", "session/${ServerModels.encodedPath(sessionId)}/trace", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    private fun send(
        method: String,
        path: String,
        body: String?,
    ): HttpReply {
        val reply = transport.call(method, "$root/$path", token, body)
        if (reply.status !in 200..299) throw TransportFailure(ServerModels.failureFor(reply))
        return reply
    }
}

object TraceParser {
    fun parseTrace(body: String): RunTrace? {
        val root = objectOf(body) ?: return null
        val sessionId = root.text("session_id") ?: return null
        val turns = (root["turns"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.let(::turn) }
        return RunTrace(sessionId = sessionId, turns = turns)
    }

    private fun turn(row: JsonObject): TraceTurn? {
        val messageId = row.text("message_id") ?: return null
        return TraceTurn(
            messageId = messageId,
            startedAtMs = row.long("started_at_ms") ?: 0L,
            endedAtMs = row.long("ended_at_ms"),
            model = row.text("model"),
            server = row.text("server"),
            stopReason = row.text("stop_reason"),
            tokens = (row["tokens"] as? JsonObject)?.let(::tokens),
            toolCalls = (row["tool_calls"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.let(::toolCall) },
            errors = row.strings("errors"),
            reverts = row.strings("reverts"),
        )
    }

    private fun tokens(row: JsonObject): TraceTokens =
        TraceTokens(
            promptTokens = row.long("prompt_tokens") ?: 0L,
            completionTokens = row.long("completion_tokens") ?: 0L,
            totalTokens = row.long("total_tokens") ?: 0L,
        )

    private fun toolCall(row: JsonObject): TraceToolCall? {
        val id = row.text("tool_call_id") ?: return null
        val name = row.text("name") ?: return null
        return TraceToolCall(
            toolCallId = id,
            name = name,
            connector = row.text("connector"),
            durationMs = row.long("duration_ms"),
            status = row.text("status"),
            rung = row.text("rung"),
            approvalRequested = row.flag("approval_requested"),
        )
    }

    private fun objectOf(body: String): JsonObject? =
        runCatching { WhelkJson.parseToJsonElement(body) as? JsonObject }.getOrNull()

    private fun JsonObject.text(key: String): String? =
        (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull?.takeIf { it.isNotEmpty() }

    private fun JsonObject.flag(key: String): Boolean = (this[key] as? JsonPrimitive)?.booleanOrNull == true

    private fun JsonObject.long(key: String): Long? = (this[key] as? JsonPrimitive)?.longOrNull

    private fun JsonObject.strings(key: String): List<String> =
        (this[key] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content }
}
