package app.whelk.core.net

import android.content.Context
import app.whelk.core.R
import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.HttpConnections
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.io.BufferedReader
import java.net.HttpURLConnection

data class Enrollment(
    val address: String,
    val prefix: String,
    val serverPublicKey: String,
    val serverEndpoint: String,
    val reach: String,
    val config: String,
)

sealed interface OverlayProblem {
    data class ServerSaidNo(
        val sentence: String,
    ) : OverlayProblem

    data object Incomplete : OverlayProblem

    data object Unreachable : OverlayProblem

    data object RouterSilent : OverlayProblem

    data class Refused(
        val error: AdapterError,
    ) : OverlayProblem

    fun userMessage(context: Context): String =
        when (this) {
            is ServerSaidNo -> sentence
            is Refused -> error.userMessage(context)
            Incomplete -> context.getString(R.string.net_answer_incomplete)
            Unreachable -> context.getString(R.string.net_server_unreachable)
            RouterSilent -> context.getString(R.string.net_router_silent)
        }
}

class OverlayFailure(
    val problem: OverlayProblem,
) : Exception()

@Serializable
private data class EnrollRequest(
    val device_id: String,
    val public_key: String,
)

object OverlayEnrollment {
    private val json = Json { ignoreUnknownKeys = true }

    fun enroll(
        baseUrl: String,
        token: String?,
        deviceId: String,
        publicKey: String,
    ): Result<Enrollment> =
        runCatching {
            val connection = open(baseUrl, "net/peers", token, "POST")
            connection.doOutput = true
            connection.setRequestProperty("Content-Type", "application/json")
            connection.outputStream.use {
                it.write(json.encodeToString(EnrollRequest(deviceId, publicKey)).toByteArray())
            }
            val body = read(connection)
            if (connection.responseCode !in 200..299) {
                throw OverlayFailure(refusal(body))
            }
            parse(body) ?: throw OverlayFailure(OverlayProblem.Incomplete)
        }

    fun leave(
        baseUrl: String,
        token: String?,
        deviceId: String,
    ): Result<Unit> =
        runCatching {
            val connection = open(baseUrl, "net/peers/${encodePath(deviceId)}", token, "DELETE")
            val body = read(connection)
            if (connection.responseCode !in 200..299) {
                throw OverlayFailure(refusal(body))
            }
            Unit
        }

    fun openPort(
        baseUrl: String,
        token: String?,
    ): Result<Opened> =
        runCatching {
            val connection = open(baseUrl, "net/peers/reachability", token, "POST")
            connection.doOutput = true
            connection.setRequestProperty("Content-Type", "application/json")
            connection.outputStream.use { it.write("{}".toByteArray()) }
            val value = json.parseToJsonElement(read(connection)).jsonObject
            if (value["opened"]?.jsonPrimitive?.content == "true") {
                Opened(
                    port = value["port"]?.jsonPrimitive?.content.orEmpty(),
                    how = value["how"]?.jsonPrimitive?.content.orEmpty(),
                )
            } else {
                throw OverlayFailure(
                    value["error"]?.jsonPrimitive?.content?.let(OverlayProblem::ServerSaidNo)
                        ?: OverlayProblem.RouterSilent,
                )
            }
        }

    data class Opened(
        val port: String,
        val how: String,
    )

    internal fun parse(body: String): Enrollment? =
        runCatching {
            val value = json.parseToJsonElement(body).jsonObject
            Enrollment(
                address = value["address"]!!.jsonPrimitive.content,
                prefix = value["prefix"]!!.jsonPrimitive.content,
                serverPublicKey = value["server_public_key"]!!.jsonPrimitive.content,
                serverEndpoint = value["server_endpoint"]!!.jsonPrimitive.content,
                reach = value["reach"]?.jsonPrimitive?.content ?: "solo",
                config = value["config"]!!.jsonPrimitive.content,
            )
        }.getOrNull()?.takeIf { wellformed(it) }

    internal fun wellformed(enrollment: Enrollment): Boolean =
        uniffi.whelk_core.overlayAddressIsWellformed(enrollment.address) &&
            uniffi.whelk_core.overlayPublicKeyIsWellformed(enrollment.serverPublicKey) &&
            uniffi.whelk_core.overlayEndpointIsWellformed(enrollment.serverEndpoint) &&
            enrollment.reach in setOf("solo", "family", "team")

    internal fun refusal(body: String): OverlayProblem =
        runCatching {
            json
                .parseToJsonElement(body)
                .jsonObject["error"]!!
                .jsonPrimitive.content
        }.getOrNull()?.let(OverlayProblem::ServerSaidNo) ?: OverlayProblem.Unreachable

    internal fun encodePath(segment: String): String =
        java.net.URLEncoder
            .encode(segment, "UTF-8")
            .replace("+", "%20")

    private fun open(
        baseUrl: String,
        path: String,
        token: String?,
        method: String,
    ): HttpURLConnection =
        HttpConnections
            .open("${baseUrl.trimEnd('/')}/$path", method)
            .apply {
                token?.takeIf { it.isNotBlank() }?.let { setRequestProperty("Authorization", "Bearer $it") }
            }

    private fun read(connection: HttpURLConnection): String =
        runCatching {
            val stream = if (connection.responseCode in 200..299) connection.inputStream else connection.errorStream
            stream?.bufferedReader()?.use(BufferedReader::readText).orEmpty()
        }.getOrDefault("")
}

fun Throwable.overlayProblem(): OverlayProblem =
    when (this) {
        is OverlayFailure -> problem
        is AdapterException -> OverlayProblem.Refused(error)
        else -> OverlayProblem.Unreachable
    }
