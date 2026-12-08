package app.whelk.core

import android.content.Context
import app.whelk.core.adapter.AdapterError
import app.whelk.core.event.ErrorCode
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.SessionError
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.TranscriptState
import app.whelk.core.event.WhelkJson
import uniffi.whelk_core.AnthropicStreamDecoder
import uniffi.whelk_core.ChatFailure
import uniffi.whelk_core.ChatStreamDecoder
import uniffi.whelk_core.TimedEvent
import uniffi.whelk_core.foldEventLog
import uniffi.whelk_core.whelkCoreVersion

object WhelkCore {
    val version: String get() = whelkCoreVersion()
}

fun foldEvents(events: List<TimedSessionEvent>): TranscriptState {
    val rows =
        events.map { row ->
            TimedEvent(
                timestampMs = row.timestampMs,
                eventJson = WhelkJson.encodeToString(SessionEvent.serializer(), row.event),
            )
        }
    val json = foldEventLog(rows)
    if (json.isEmpty()) throw LogDecodeException("whelk-core refused the event log")
    return runCatching { WhelkJson.decodeFromString(TranscriptState.serializer(), json) }
        .getOrElse { throw LogDecodeException("TranscriptState failed to decode: ${it.message}") }
}

data class TimedSessionEvent(
    val timestampMs: Long?,
    val event: SessionEvent,
)

class LogDecodeException(
    val detail: String,
) : Exception(detail)

class RustStreamDecoder internal constructor(
    private val obj: DecoderObject,
    private val context: Context,
) : AutoCloseable {
    fun push(bytes: ByteArray): List<SessionEvent> = decode(obj.push(bytes))

    fun finishInput(): List<SessionEvent> = decode(obj.finishInput())

    fun finishTurn(outcome: StreamOutcome): List<SessionEvent> = decode(obj.finish(outcome.wire))

    val decodedChunks: Int get() = obj.decodedChunks().toInt()

    val sawDone: Boolean get() = obj.sawDone()

    val sawFinishReason: Boolean get() = obj.sawFinishReason()

    val errorMessageId: String? get() = obj.errorMessageId()

    override fun close() = obj.close()

    internal fun decode(lines: List<String>): List<SessionEvent> =
        lines.map { line ->
            runCatching { WhelkJson.decodeFromString(SessionEvent.serializer(), line) }.getOrElse {
                SessionEvent.Failure(
                    SessionError(
                        code = ErrorCode.DECODE,
                        message = context.getString(R.string.error_stream_unreadable),
                        underlying = "whelk-core stream line failed to decode: $line",
                        messageId = errorMessageId,
                        messageKey = ErrorReason.STREAM_UNREADABLE,
                    ),
                )
            }
        }
}

class ChatTurnDecoder private constructor(
    private val context: Context,
    private val core: DecoderObject,
) : AutoCloseable {
    companion object {
        fun chat(
            context: Context,
            assistantMessageId: String,
            requestedModel: String,
        ) = ChatTurnDecoder(context, ChatDecoder(ChatStreamDecoder(assistantMessageId, requestedModel)))

        fun anthropic(
            context: Context,
            assistantMessageId: String,
            requestedModel: String,
        ) = ChatTurnDecoder(context, AnthropicDecoder(AnthropicStreamDecoder(assistantMessageId, requestedModel)))
    }

    private val lines = RustStreamDecoder(core, context)

    fun push(bytes: ByteArray): List<SessionEvent> = lines.push(bytes)

    fun endOfStream(): List<SessionEvent> = lines.decode(core.endOfStream())

    fun answerGone(): List<SessionEvent> = lines.decode(core.answerGone())

    fun fail(
        failure: ChatFailure,
        attempts: Int,
    ): List<SessionEvent> = lines.decode(core.fail(failure, attempts.toUInt()))

    fun refuse(refusal: AdapterError): List<SessionEvent> =
        listOf(SessionEvent.Failure(refusal.sessionError(context, lines.errorMessageId))) +
            lines.finishTurn(StreamOutcome.FAILED)

    fun cancel(): List<SessionEvent> = lines.finishTurn(StreamOutcome.CANCELLED)

    val decodedChunks: Int get() = lines.decodedChunks

    val isComplete: Boolean get() = lines.sawDone || lines.sawFinishReason

    override fun close() = lines.close()
}

enum class StreamOutcome(
    val wire: String,
) {
    COMPLETED("completed"),
    CANCELLED("cancelled"),
    FAILED("failed"),
}

internal interface DecoderObject : AutoCloseable {
    fun push(bytes: ByteArray): List<String>

    fun finishInput(): List<String>

    fun finish(outcome: String): List<String>

    fun decodedChunks(): UInt

    fun sawDone(): Boolean

    fun sawFinishReason(): Boolean

    fun errorMessageId(): String?

    fun endOfStream(): List<String>

    fun answerGone(): List<String>

    fun fail(
        failure: ChatFailure,
        attempts: UInt,
    ): List<String>
}

private class ChatDecoder(
    private val inner: ChatStreamDecoder,
) : DecoderObject {
    override fun push(bytes: ByteArray) = inner.push(bytes)

    override fun finishInput() = inner.finishInput()

    override fun finish(outcome: String) = inner.finish(outcome)

    override fun decodedChunks() = inner.decodedChunks()

    override fun sawDone() = inner.sawDone()

    override fun sawFinishReason() = inner.sawFinishReason()

    override fun errorMessageId() = inner.errorMessageId()

    override fun endOfStream() = inner.endOfStream()

    override fun answerGone() = inner.answerGone()

    override fun fail(
        failure: ChatFailure,
        attempts: UInt,
    ) = inner.fail(failure, attempts)

    override fun close() = inner.close()
}

private class AnthropicDecoder(
    private val inner: AnthropicStreamDecoder,
) : DecoderObject {
    override fun push(bytes: ByteArray) = inner.push(bytes)

    override fun finishInput() = inner.finishInput()

    override fun finish(outcome: String) = inner.finish(outcome)

    override fun decodedChunks() = inner.decodedChunks()

    override fun sawDone() = inner.sawDone()

    override fun sawFinishReason() = inner.sawFinishReason()

    override fun errorMessageId() = inner.errorMessageId()

    override fun endOfStream() = inner.endOfStream()

    override fun answerGone() = inner.answerGone()

    override fun fail(
        failure: ChatFailure,
        attempts: UInt,
    ) = inner.fail(failure, attempts)

    override fun close() = inner.close()
}
