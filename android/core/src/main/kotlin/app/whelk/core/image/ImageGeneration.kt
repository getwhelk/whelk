package app.whelk.core.image

import android.content.Context
import app.whelk.core.R
import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.HttpConnections
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.whelk_core.ImageAsk
import uniffi.whelk_core.ImageWireDialect
import uniffi.whelk_core.WireRequest
import uniffi.whelk_core.imageDecode
import uniffi.whelk_core.imageGenerationSeconds
import uniffi.whelk_core.imageMimeType
import uniffi.whelk_core.imageRequest

enum class ImageDialect(
    val wire: String,
) {
    OPENAI_COMPATIBLE("openai_compatible"),

    AUTOMATIC1111("automatic1111"),
    ;

    val displayName: String
        get() =
            when (this) {
                OPENAI_COMPATIBLE -> "OpenAI-compatible"
                AUTOMATIC1111 -> "Draw Things / AUTOMATIC1111"
            }

    companion object {
        fun fromWire(value: String?): ImageDialect = entries.firstOrNull { it.wire == value } ?: OPENAI_COMPATIBLE
    }
}

data class ImageGenerationRequest(
    val prompt: String,
    val model: String? = null,
    val width: Int = 1024,
    val height: Int = 1024,
)

sealed interface ImageGenerationProblem {
    data object NotConfigured : ImageGenerationProblem

    data object InvalidEndpoint : ImageGenerationProblem

    data object CleartextToPublicHost : ImageGenerationProblem

    data object AmbiguousHost : ImageGenerationProblem

    data class Http(
        val status: Int,
    ) : ImageGenerationProblem

    data object NoImage : ImageGenerationProblem

    data class Transport(
        val detail: String,
    ) : ImageGenerationProblem

    fun message(context: Context): String =
        when (this) {
            NotConfigured -> context.getString(R.string.image_not_configured)
            InvalidEndpoint -> context.getString(R.string.image_invalid_endpoint)
            CleartextToPublicHost -> context.getString(R.string.error_cleartext_public)
            AmbiguousHost -> context.getString(R.string.error_ambiguous_host)
            is Http -> context.getString(R.string.image_http, status.toString())
            NoImage -> context.getString(R.string.image_no_image)
            is Transport -> context.getString(R.string.image_transport)
        }
}

class ImageGenerationException(
    val problem: ImageGenerationProblem,
) : Exception(problem.toString())

class ImageGenerationClient(
    private val baseUrl: String,
    private val dialect: ImageDialect,
    private val apiKey: String? = null,
) {
    fun request(request: ImageGenerationRequest): WireRequest =
        imageRequest(
            baseUrl,
            dialect.core,
            apiKey,
            ImageAsk(request.prompt, request.model, request.width.toUInt(), request.height.toUInt()),
        )

    fun decodeImage(body: String): ByteArray = imageDecode(dialect.core, body) ?: throw noImage()

    suspend fun generate(request: ImageGenerationRequest): ByteArray =
        withContext(Dispatchers.IO) {
            val connection =
                try {
                    HttpConnections.open(request(request), GENERATION_TIMEOUT_MILLIS)
                } catch (failure: AdapterException) {
                    throw ImageGenerationException(
                        when (failure.error) {
                            is AdapterError.CleartextToPublicHost ->
                                ImageGenerationProblem.CleartextToPublicHost

                            is AdapterError.AmbiguousHostLiteral ->
                                ImageGenerationProblem.AmbiguousHost

                            else -> ImageGenerationProblem.InvalidEndpoint
                        },
                    )
                }
            try {
                val status = connection.responseCode
                if (status !in 200..299) {
                    throw ImageGenerationException(ImageGenerationProblem.Http(status))
                }
                decodeImage(connection.inputStream.bufferedReader().use { it.readText() })
            } catch (failure: ImageGenerationException) {
                throw failure
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Throwable) {
                throw ImageGenerationException(
                    ImageGenerationProblem.Transport(failure.toString()),
                )
            } finally {
                connection.disconnect()
            }
        }

    private fun noImage() = ImageGenerationException(ImageGenerationProblem.NoImage)

    companion object {
        val GENERATION_TIMEOUT_MILLIS = imageGenerationSeconds().toInt() * 1000

        fun mimeType(bytes: ByteArray): String = imageMimeType(bytes)
    }
}

private val ImageDialect.core: ImageWireDialect
    get() =
        when (this) {
            ImageDialect.OPENAI_COMPATIBLE -> ImageWireDialect.OPENAI_COMPATIBLE
            ImageDialect.AUTOMATIC1111 -> ImageWireDialect.AUTOMATIC1111
        }
