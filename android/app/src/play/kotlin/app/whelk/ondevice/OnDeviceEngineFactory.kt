package app.whelk.ondevice

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import app.whelk.R
import app.whelk.core.adapter.ChatRequest
import app.whelk.core.event.Channel
import app.whelk.core.event.ErrorCode
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.MessageDelta
import app.whelk.core.event.MessageEnd
import app.whelk.core.event.MessageStart
import app.whelk.core.event.Role
import app.whelk.core.event.SessionError
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.StopReason
import app.whelk.core.ondevice.OnDeviceEngine
import app.whelk.core.ondevice.OnDeviceImages
import com.google.mlkit.genai.common.FeatureStatus
import com.google.mlkit.genai.prompt.Generation
import com.google.mlkit.genai.prompt.content
import com.google.mlkit.genai.prompt.generateContentRequest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn

object OnDeviceEngineFactory {
    fun create(context: Context): OnDeviceEngine = GeminiNanoEngine(context.applicationContext)
}

private class GeminiNanoEngine(
    private val context: Context,
) : OnDeviceEngine {
    override val displayName: String = "Gemini Nano"

    override val modelId: String = "gemini-nano"

    override val inputTokenLimit: Int = 4000

    override val acceptsImages: Boolean = true

    override suspend fun availability(): OnDeviceEngine.Availability {
        val model =
            runCatching { Generation.getClient() }.getOrElse {
                return OnDeviceEngine.Availability.Unsupported(
                    OnDeviceEngine.Availability.Reason.AICORE_UNAVAILABLE,
                )
            }
        return try {
            when (model.checkStatus()) {
                FeatureStatus.AVAILABLE -> OnDeviceEngine.Availability.Available
                FeatureStatus.DOWNLOADABLE, FeatureStatus.DOWNLOADING ->
                    OnDeviceEngine.Availability.Downloadable

                FeatureStatus.UNAVAILABLE ->
                    OnDeviceEngine.Availability.Unsupported(
                        OnDeviceEngine.Availability.Reason.DEVICE_TOO_OLD,
                    )

                else ->
                    OnDeviceEngine.Availability.Unsupported(
                        OnDeviceEngine.Availability.Reason.UNKNOWN,
                    )
            }
        } catch (cancellation: CancellationException) {
            throw cancellation
        } catch (failure: Throwable) {
            OnDeviceEngine.Availability.Unsupported(
                OnDeviceEngine.Availability.Reason.AICORE_UNAVAILABLE,
            )
        } finally {
            runCatching { model.close() }
        }
    }

    override fun stream(request: ChatRequest): Flow<SessionEvent> =
        flow {
            emit(
                SessionEvent.Start(
                    MessageStart(
                        messageId = request.assistantMessageId,
                        role = Role.ASSISTANT,
                        model = displayName,
                        server = displayName,
                    ),
                ),
            )

            val model =
                try {
                    Generation.getClient()
                } catch (failure: Throwable) {
                    emitFailure(
                        request,
                        context.getString(app.whelk.core.R.string.error_on_device_unavailable),
                        ErrorReason.ON_DEVICE_UNAVAILABLE,
                        failure,
                    )
                    return@flow
                }

            try {
                var emitted = ""
                val images = decodeImages(request)
                val stream =
                    if (images.isEmpty()) {
                        model.generateContentStream(flattenPrompt(request))
                    } else {
                        model.generateContentStream(
                            generateContentRequest(
                                content {
                                    images.forEach { image(it) }
                                    text(flattenPrompt(request))
                                },
                            ) {},
                        )
                    }
                stream.collect { response ->
                    val text =
                        response.candidates
                            .firstOrNull()
                            ?.text
                            .orEmpty()
                    if (text.isEmpty()) return@collect
                    val delta = if (text.startsWith(emitted)) text.substring(emitted.length) else text
                    if (delta.isEmpty()) return@collect
                    emitted += delta
                    emit(
                        SessionEvent.Delta(
                            MessageDelta(
                                messageId = request.assistantMessageId,
                                channel = Channel.TEXT,
                                text = delta,
                            ),
                        ),
                    )
                }
                emit(
                    SessionEvent.End(
                        MessageEnd(
                            messageId = request.assistantMessageId,
                            stopReason = StopReason.NATURAL,
                        ),
                    ),
                )
                emit(SessionEvent.Done)
            } catch (cancellation: CancellationException) {
                emit(
                    SessionEvent.End(
                        MessageEnd(
                            messageId = request.assistantMessageId,
                            stopReason = StopReason.CANCELLED,
                        ),
                    ),
                )
                emit(SessionEvent.Done)
                throw cancellation
            } catch (failure: Throwable) {
                emitFailure(
                    request,
                    context.getString(app.whelk.core.R.string.error_on_device_interrupted),
                    ErrorReason.ON_DEVICE_INTERRUPTED,
                    failure,
                )
            } finally {
                runCatching { model.close() }
            }
        }.flowOn(Dispatchers.IO)

    private suspend fun kotlinx.coroutines.flow.FlowCollector<SessionEvent>.emitFailure(
        request: ChatRequest,
        message: String,
        reason: ErrorReason,
        failure: Throwable,
    ) {
        emit(
            SessionEvent.Failure(
                SessionError(
                    code = ErrorCode.SERVER,
                    message = message,
                    underlying = failure.toString(),
                    messageId = request.assistantMessageId,
                    messageKey = reason,
                ),
            ),
        )
        emit(
            SessionEvent.End(
                MessageEnd(messageId = request.assistantMessageId, stopReason = StopReason.ERROR),
            ),
        )
        emit(SessionEvent.Done)
    }

    private fun decodeImages(request: ChatRequest): List<Bitmap> =
        OnDeviceImages.bytes(request).mapNotNull {
            runCatching { BitmapFactory.decodeByteArray(it, 0, it.size) }.getOrNull()
        }

    private fun flattenPrompt(request: ChatRequest): String =
        buildString {
            request.systemPrompt?.takeIf { it.isNotEmpty() }?.let {
                append(it)
                append("\n\n")
            }
            val history = request.messages.dropLast(1)
            for (message in history) {
                append(if (message.role == Role.USER) "User: " else "Assistant: ")
                append(message.content)
                append("\n\n")
            }
            request.messages.lastOrNull()?.let { append(it.content) }
        }
}
