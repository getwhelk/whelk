package app.whelk.core.adapter

import app.whelk.core.event.SessionError
import app.whelk.core.event.WhelkJson
import uniffi.whelk_core.ChatFailure
import uniffi.whelk_core.ServerExposure
import uniffi.whelk_core.WireRequest
import uniffi.whelk_core.resolveUnitSystem
import uniffi.whelk_core.serverExposure
import uniffi.whelk_core.unitSystemFromWire
import uniffi.whelk_core.unitSystemWire
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL

internal object HttpConnections {
    const val CONNECT_TIMEOUT_MILLIS = 15_000

    const val STREAM_IDLE_TIMEOUT_MILLIS = 300_000

    const val REQUEST_TIMEOUT_MILLIS = 15_000

    fun open(
        url: String,
        method: String,
        readTimeoutMillis: Int = REQUEST_TIMEOUT_MILLIS,
        connectTimeoutMillis: Int = CONNECT_TIMEOUT_MILLIS,
    ): HttpURLConnection {
        when (serverExposure(url)) {
            ServerExposure.EXPOSED -> throw AdapterException(AdapterError.CleartextToPublicHost)
            ServerExposure.AMBIGUOUS_HOST -> throw AdapterException(AdapterError.AmbiguousHostLiteral)
            ServerExposure.LOOPBACK,
            ServerExposure.PRIVATE_NETWORK,
            ServerExposure.ENCRYPTED,
            ServerExposure.TUNNELED,
            -> Unit
        }
        val connection =
            try {
                URL(url).openConnection() as HttpURLConnection
            } catch (failure: Exception) {
                throw AdapterException(AdapterError.InvalidBaseUrl(url))
            }
        connection.requestMethod = method
        connection.connectTimeout = connectTimeoutMillis
        connection.readTimeout = readTimeoutMillis
        connection.instanceFollowRedirects = true
        connection.useCaches = false
        return connection
    }

    private const val ERROR_BODY_LIMIT = 16_384

    fun open(
        wire: WireRequest,
        readTimeoutMillis: Int = REQUEST_TIMEOUT_MILLIS,
    ): HttpURLConnection {
        val connection = open(wire.url, wire.method, readTimeoutMillis)
        wire.headers.forEach { connection.setRequestProperty(it.name, it.value) }
        val zone = java.util.TimeZone.getDefault()
        connection.setRequestProperty("x-whelk-timezone", zone.id)
        connection.setRequestProperty(
            "x-whelk-tz-offset-min",
            (zone.getOffset(System.currentTimeMillis()) / 60000).toString(),
        )
        val locale = java.util.Locale.getDefault()
        val deviceImperial = locale.country == "US"
        val units = unitSystemWire(resolveUnitSystem(unitSystemFromWire(UnitPreference.stored), deviceImperial))
        if (units != "system") connection.setRequestProperty("x-whelk-units", units)
        wire.body?.let { body ->
            connection.doOutput = true
            connection.setChunkedStreamingMode(0)
            connection.outputStream.use { it.write(body.encodeToByteArray()) }
        }
        return connection
    }

    fun validate(connection: HttpURLConnection) {
        val status = connection.responseCode
        if (status in 200..299) return
        val body =
            if (status == 429) ByteArray(0) else connection.errorStream?.let { readBounded(it, ERROR_BODY_LIMIT) }
        throw ChatFailed(
            ChatFailure.Http(
                status = status.toUShort(),
                body = body ?: ByteArray(0),
                retryAfter = connection.getHeaderField("Retry-After"),
                nowSeconds = System.currentTimeMillis() / 1000,
            ),
        )
    }

    fun classified(errorJson: String): AdapterException =
        AdapterException(AdapterError.Classified(WhelkJson.decodeFromString(SessionError.serializer(), errorJson)))

    private fun readBounded(
        stream: InputStream,
        limit: Int,
    ): ByteArray {
        val buffer = ByteArray(limit)
        var total = 0
        while (total < limit) {
            val read = stream.read(buffer, total, limit - total)
            if (read < 0) break
            total += read
        }
        return buffer.copyOf(total)
    }
}

internal class ChatFailed(
    val failure: ChatFailure,
) : Exception()
