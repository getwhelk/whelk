package app.whelk.core.adapter

import android.content.Context
import android.net.ConnectivityManager
import app.whelk.core.ChatTurnDecoder
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.withContext
import uniffi.whelk_core.ChatFailure
import uniffi.whelk_core.ChatWireMessage
import uniffi.whelk_core.ChatWireTurn
import uniffi.whelk_core.ListedModel
import uniffi.whelk_core.TransportFailure
import uniffi.whelk_core.chatFailureErrorJson
import uniffi.whelk_core.chatResumableHeader
import uniffi.whelk_core.chatTurnIsResumable
import uniffi.whelk_core.endpointIsCloud
import uniffi.whelk_core.openaiChatRequest
import uniffi.whelk_core.openaiModelsFromBody
import uniffi.whelk_core.openaiModelsRequest
import uniffi.whelk_core.openaiResumeRequest
import uniffi.whelk_core.queuedSendWaitMillis
import uniffi.whelk_core.transportFailureIsTransient
import java.io.IOException
import java.io.InputStream
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.NoRouteToHostException
import java.net.SocketException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.net.UnknownServiceException

class OpenAICompatAdapter(
    private val context: Context,
    private val baseUrl: String,
    private val apiKey: String? = null,
    private val dialect: Dialect = Dialect.GENERIC,
    private val retryDelaysMillis: List<Long> = listOf(500, 2_000),
    private val onTransportStatus: ((TransportStatus) -> Unit)? = null,
    private val conversationId: String? = null,
    private val onUpstreamAnswered: ((UpstreamAnswer) -> Unit)? = null,
    private val isOnline: () -> Boolean = { context.hasActiveNetwork() },
) : InferenceAdapter {
    override fun stream(request: ChatRequest): Flow<SessionEvent> =
        flow {
            var attempt = 1
            var queued = 0u
            while (true) {
                val decoder = ChatTurnDecoder.chat(context, request.assistantMessageId, request.model)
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
                    val wait =
                        if (waitsForNetwork(failure, decoder.decodedChunks, isOnline())) {
                            queuedSendWaitMillis(queued++)
                        } else {
                            null
                        }
                    if (wait != null) {
                        onTransportStatus?.invoke(TransportStatus.QUEUED)
                        delay(wait.toLong())
                        continue
                    }
                    val classified = chatFailure(failure)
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
        val wire = openaiChatRequest(chatTurn(request)) ?: throw ChatFailed(ChatFailure.InvalidBaseUrl(baseUrl))
        val connection = HttpConnections.open(wire, HttpConnections.STREAM_IDLE_TIMEOUT_MILLIS)
        val resumed = mutableListOf<HttpURLConnection>()
        try {
            onTransportStatus?.invoke(TransportStatus.STREAMING)
            HttpConnections.validate(connection)
            UpstreamAnswer.from(connection)?.let { answer -> onUpstreamAnswered?.invoke(answer) }

            val turn =
                request.assistantMessageId.takeIf {
                    connection.getHeaderField(chatResumableHeader()) == "1" && chatTurnIsResumable(it)
                }
            val reader =
                ChatAnswerReader(
                    turn = turn,
                    reopen = { path -> openResume(path, resumed) },
                    onReconnecting = { onTransportStatus?.invoke(TransportStatus.RECONNECTING) },
                )
            val line = java.io.ByteArrayOutputStream(READ_BUFFER)
            val ending =
                reader.read(connection.inputStream, { decoder.isComplete }) { chunk, read ->
                    for (index in 0 until read) {
                        val byte = chunk[index]
                        line.write(byte.toInt())
                        if (byte == NEWLINE) {
                            emit(decoder.push(line.toByteArray()))
                            line.reset()
                        }
                    }
                }
            if (ending is ChatAnswerReader.Ending.Failed) {
                throw TransportFailed(TransportFailure.CONNECTION_LOST, ending.cause)
            }
            if (line.size() > 0) emit(decoder.push(line.toByteArray()))
            emit(if (ending is ChatAnswerReader.Ending.Gone) decoder.answerGone() else decoder.endOfStream())
        } finally {
            connection.disconnect()
            resumed.forEach { it.disconnect() }
        }
    }

    private fun chatTurn(request: ChatRequest) =
        ChatWireTurn(
            baseUrl = baseUrl,
            apiKey = apiKey,
            dialect = dialect.wire,
            conversationId = conversationId,
            assistantMessageId = request.assistantMessageId,
            model = request.model,
            systemPrompt = request.systemPrompt,
            messages = request.messages.map(::wireMessage),
            temperature = request.temperature,
            maxTokens = request.maxTokens?.toLong(),
            reasoningEffort = request.reasoningEffort,
        )

    private fun openResume(
        path: String,
        opened: MutableList<HttpURLConnection>,
    ): InputStream? {
        val wire = openaiResumeRequest(baseUrl, apiKey, dialect.wire, path) ?: return null
        val connection = HttpConnections.open(wire, HttpConnections.STREAM_IDLE_TIMEOUT_MILLIS)
        opened += connection
        return when (val status = connection.responseCode) {
            in 200..299 -> {
                onTransportStatus?.invoke(TransportStatus.STREAMING)
                connection.inputStream
            }
            404, 410 -> null
            else -> throw IOException("http status: $status")
        }
    }

    override suspend fun models(): List<ModelInfo> =
        withContext(Dispatchers.IO) {
            val wire =
                openaiModelsRequest(baseUrl, apiKey, dialect.wire)
                    ?: throw classified(ChatFailure.InvalidBaseUrl(baseUrl))
            val connection = HttpConnections.open(wire)
            try {
                try {
                    HttpConnections.validate(connection)
                } catch (failed: ChatFailed) {
                    throw classified(failed.failure)
                }
                val listed =
                    openaiModelsFromBody(connection.inputStream.readBytes())
                        ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
                val models = listed.map(::modelInfo)
                if (endpointIsCloud(baseUrl)) {
                    models.map {
                        if (it.exposure == null) it.copy(exposure = ModelExposure.CLOUD) else it
                    }
                } else {
                    models
                }
            } finally {
                connection.disconnect()
            }
        }

    private fun classified(failure: ChatFailure): AdapterException =
        HttpConnections.classified(chatFailureErrorJson(failure, null, 1u))

    private class TransportFailed(
        val kind: TransportFailure,
        val dropped: IOException,
    ) : IOException(dropped)

    companion object {
        private const val READ_BUFFER = 4096
        private const val NEWLINE: Byte = 0x0A

        fun waitsForNetwork(
            failure: Throwable,
            decodedChunks: Int,
            online: Boolean,
        ): Boolean = !online && decodedChunks == 0 && failure is IOException

        internal fun chatFailure(failure: Throwable): ChatFailure =
            when (failure) {
                is ChatFailed -> failure.failure
                is TransportFailed -> ChatFailure.Transport(failure.kind, failure.dropped.toString())
                is IOException -> ChatFailure.Transport(transportKind(failure), failure.toString())
                else -> ChatFailure.Unclassified(failure.toString())
            }

        internal fun transportKind(failure: IOException): TransportFailure =
            when (failure) {
                is SocketTimeoutException -> TransportFailure.TIMED_OUT
                is UnknownHostException -> TransportFailure.UNKNOWN_HOST
                is ConnectException, is NoRouteToHostException -> TransportFailure.CANNOT_CONNECT
                is UnknownServiceException -> TransportFailure.TRANSPORT_SECURITY
                is SocketException -> TransportFailure.CONNECTION_LOST
                else -> TransportFailure.OTHER
            }

        internal fun modelInfo(model: ListedModel): ModelInfo =
            ModelInfo(
                id = model.id,
                ownedBy = model.ownedBy,
                exposure = ModelExposure.entries.firstOrNull { it.name.lowercase() == model.exposure },
                reasoning = model.reasoning,
            )

        internal fun wireMessage(message: ChatMessage): ChatWireMessage =
            ChatWireMessage(
                role = message.role.wire,
                content = message.content,
                imageUrls = message.attachments.filter { it.kind == MessageAttachment.Kind.IMAGE }.map { it.dataUrl },
            )
    }
}

val Role.wire: String
    get() =
        when (this) {
            Role.USER -> "user"
            Role.ASSISTANT -> "assistant"
            Role.SYSTEM -> "system"
            Role.TOOL -> "tool"
            Role.UNKNOWN -> "user"
        }

internal fun ChatFailure.isTransient(): Boolean = this is ChatFailure.Transport && transportFailureIsTransient(kind)

private fun Context.hasActiveNetwork(): Boolean =
    getSystemService(ConnectivityManager::class.java)?.activeNetwork != null
