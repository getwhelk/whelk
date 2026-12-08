package app.whelk.core.adapter

import app.whelk.core.storage.ServerConfig
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

class HubPushClient {
    suspend fun registerEndpoint(
        server: ServerConfig,
        endpoint: String,
        bearer: String?,
    ) = post(server, "push/register", buildJsonObject { put("endpoint", endpoint) }.toString(), bearer)

    suspend fun unregisterEndpoint(
        server: ServerConfig,
        endpoint: String,
        bearer: String?,
    ) = post(server, "push/unregister", buildJsonObject { put("token", endpoint) }.toString(), bearer)

    private suspend fun post(
        server: ServerConfig,
        path: String,
        body: String,
        bearer: String?,
    ) = withContext(Dispatchers.IO) {
        val url = server.baseUrl.trim().trimEnd('/') + "/" + path
        val connection = HttpConnections.open(url, "POST")
        try {
            bearer?.takeIf { it.isNotEmpty() }?.let {
                connection.setRequestProperty("Authorization", "Bearer $it")
            }
            connection.setRequestProperty("Content-Type", "application/json")
            connection.doOutput = true
            connection.outputStream.use { it.write(body.encodeToByteArray()) }
            val status = connection.responseCode
            if (status !in 200..299) {
                throw AdapterException(AdapterError.Http(status))
            }
        } finally {
            connection.disconnect()
        }
    }
}
