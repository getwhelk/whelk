package app.whelk.core.storage

import app.whelk.core.adapter.HttpConnections
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class AgentRouteProber(
    private val probe: suspend (String) -> Boolean = ::defaultProbe,
) {
    suspend fun firstReachable(urls: List<String>): Reachable? {
        for ((index, url) in urls.withIndex()) {
            if (probe(url)) return Reachable(url = url, index = index)
        }
        return null
    }

    data class Reachable(
        val url: String,
        val index: Int,
    )

    companion object {
        const val TIMEOUT_MILLIS = 2_000

        private suspend fun defaultProbe(url: String): Boolean =
            withContext(Dispatchers.IO) {
                var connection: java.net.HttpURLConnection? = null
                try {
                    connection =
                        HttpConnections.open(
                            url = url,
                            method = "GET",
                            readTimeoutMillis = TIMEOUT_MILLIS,
                            connectTimeoutMillis = TIMEOUT_MILLIS,
                        )
                    connection.responseCode > 0
                } catch (failure: Exception) {
                    false
                } finally {
                    connection?.disconnect()
                }
            }
    }
}
