package app.whelk.core.adapter

import android.content.Context
import app.whelk.core.ChatTurnDecoder
import app.whelk.core.event.SessionEvent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.withContext
import uniffi.whelk_core.AnthropicImage
import uniffi.whelk_core.AnthropicWireMessage
import uniffi.whelk_core.AnthropicWireTurn
import uniffi.whelk_core.ChatFailure
import uniffi.whelk_core.anthropicChatRequest
import uniffi.whelk_core.anthropicFailureErrorJson
import uniffi.whelk_core.anthropicModelsFromBody
import uniffi.whelk_core.anthropicModelsRequest
import java.io.ByteArrayOutputStream

class AnthropicCompatAdapter(
    private val context: Context,
    private val baseUrl: String,
    private val apiKey: String? = null,
    private val promptCaching: Boolean = true,
    private val retryDelaysMillis: List<Long> = listOf(500, 2_000),
) : InferenceAdapter {
    override fun stream(request: ChatRequest): Flow<SessionEvent> =
        flow {
            var attempt = 1
            while (true) {
                val decoder = ChatTurnDecoder.anthropic(context, request.assistantMessageId, request.model)
                try {
                    streamTurn(request, decoder) { events -> events.forEach { emit(it) } }
                    return@flow
                } catch (cancellation: CancellationException) {
                    decoder.cancel().forEach { emit(it) }
                    throw cancellation
                } catch (refusal: AdapterException) {
                    decoder.refuse(refusal.error).forEach { emit(it) }
                    return@flow
                } catch (failure: Throwable) {
                    val classified = OpenAICompatAdapter.chatFailure(failure)
                    val canRetry =
                        attempt <= retryDelaysMillis.size &&
                            decoder.decodedChunks == 0 &&
                            classified.isTransient()
                    if (!canRetry) {
                        decoder.fail(classified, attempt).forEach { emit(it) }
                        return@flow
                    }
                    delay(retryDelaysMillis[attempt - 1])
                    attempt++
                } finally {
                    decoder.close()
                }
            }
        }.flowOn(Dispatchers.IO)

    private suspend fun streamTurn(
        request: ChatRequest,
        decoder: ChatTurnDecoder,
        emit: suspend (List<SessionEvent>) -> Unit,
    ) {
        val wire = anthropicChatRequest(turn(request)) ?: throw ChatFailed(ChatFailure.InvalidBaseUrl(baseUrl))
        val connection = HttpConnections.open(wire, HttpConnections.STREAM_IDLE_TIMEOUT_MILLIS)
        try {
            HttpConnections.validate(connection)
            val stream = connection.inputStream
            val chunk = ByteArray(READ_BUFFER)
            val line = ByteArrayOutputStream(READ_BUFFER)
            while (true) {
                currentCoroutineContext().ensureActive()
                val read = stream.read(chunk)
                if (read < 0) break
                for (index in 0 until read) {
                    val byte = chunk[index]
                    line.write(byte.toInt())
                    if (byte == NEWLINE) {
                        emit(decoder.push(line.toByteArray()))
                        line.reset()
                    }
                }
            }
            if (line.size() > 0) emit(decoder.push(line.toByteArray()))
            emit(decoder.endOfStream())
        } finally {
            connection.disconnect()
        }
    }

    private fun turn(request: ChatRequest) =
        AnthropicWireTurn(
            baseUrl = baseUrl,
            apiKey = apiKey,
            promptCaching = promptCaching,
            model = request.model,
            systemPrompt = request.systemPrompt,
            messages = request.messages.map(::wireMessage),
            maxTokens = request.maxTokens?.toLong(),
            reasoningEffort = request.reasoningEffort,
        )

    override suspend fun models(): List<ModelInfo> =
        withContext(Dispatchers.IO) {
            val wire =
                anthropicModelsRequest(baseUrl, apiKey)
                    ?: throw classified(ChatFailure.InvalidBaseUrl(baseUrl))
            val connection = HttpConnections.open(wire)
            try {
                try {
                    HttpConnections.validate(connection)
                } catch (failed: ChatFailed) {
                    throw classified(failed.failure)
                }
                val listed =
                    anthropicModelsFromBody(connection.inputStream.readBytes())
                        ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
                listed.map(OpenAICompatAdapter::modelInfo)
            } finally {
                connection.disconnect()
            }
        }

    private fun classified(failure: ChatFailure): AdapterException =
        HttpConnections.classified(anthropicFailureErrorJson(failure, null, 1u))

    companion object {
        private const val READ_BUFFER = 4096
        private const val NEWLINE: Byte = 0x0A

        internal fun wireMessage(message: ChatMessage): AnthropicWireMessage =
            AnthropicWireMessage(
                role = message.role.wire,
                content = message.content,
                images =
                    message.attachments
                        .filter { it.kind == MessageAttachment.Kind.IMAGE }
                        .map { AnthropicImage(mediaType = it.mimeType, base64 = it.base64) },
            )
    }
}
