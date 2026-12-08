package app.whelk.core.discovery

import app.whelk.core.adapter.HttpConnections
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import uniffi.whelk_core.candidateName
import uniffi.whelk_core.dialectIdentityPath
import uniffi.whelk_core.dialectWire
import uniffi.whelk_core.isWhelkServerAnswer
import uniffi.whelk_core.portProbes
import uniffi.whelk_core.resolveLocalDialect
import uniffi.whelk_core.subnetHosts
import uniffi.whelk_core.whelkServerIdentityPath
import uniffi.whelk_core.whelkServerPort
import java.net.HttpURLConnection
import java.net.Inet4Address
import java.net.NetworkInterface

object LocalServerDiscovery {
    const val THIS_DEVICE: String = "127.0.0.1"

    private const val PATIENCE_MILLIS = 2_500

    data class Candidate(
        val name: String,
        val baseUrl: String,
        val kind: String,
    )

    fun interface Probe {
        fun answers(url: String): Boolean
    }

    fun interface Identity {
        fun body(url: String): String?
    }

    const val KIND_WHELK_SERVER: String = "whelk_daemon"

    fun sweep(
        host: String,
        probe: Probe,
        identity: Identity,
    ): List<Candidate> {
        val found = mutableListOf<Candidate>()
        val hub = "http://$host:${whelkServerPort()}"
        val record = identity.body("$hub/${whelkServerIdentityPath()}")
        if (record != null && isWhelkServerAnswer(record)) {
            found +=
                Candidate(
                    name = "Whelk Server ($host:${whelkServerPort()})",
                    baseUrl = hub,
                    kind = KIND_WHELK_SERVER,
                )
        }
        for (port in portProbes()) {
            val base = "http://$host:${port.port}"

            if (!probe.answers("$base/${port.modelsPath}")) continue

            val answered =
                if (port.claimants.size > 1) {
                    port.claimants.filter { claimant ->
                        val path = dialectIdentityPath(claimant) ?: return@filter false
                        probe.answers("$base/$path")
                    }
                } else {
                    emptyList()
                }

            val dialect = resolveLocalDialect(port.claimants, answered) ?: continue
            found +=
                Candidate(
                    name = candidateName(dialect, host, port.port),
                    baseUrl = base,
                    kind = dialectWire(dialect),
                )
        }
        return found
    }

    fun localIPv4s(): List<String> {
        val ips = mutableListOf<String>()
        try {
            for (iface in java.util.Collections.list(NetworkInterface.getNetworkInterfaces())) {
                if (!iface.isUp || iface.isLoopback) continue
                for (addr in java.util.Collections.list(iface.inetAddresses)) {
                    if (addr is Inet4Address && !addr.isLoopbackAddress) {
                        addr.hostAddress?.let { ips += it }
                    }
                }
            }
        } catch (error: Exception) {
        }
        return ips
    }

    suspend fun sweepLan(identity: Identity): List<Candidate> =
        coroutineScope {
            val hosts = localIPv4s().flatMap { subnetHosts(it) }.distinct()
            val probes =
                hosts.map { hostAddr ->
                    async(Dispatchers.IO) {
                        val hub = "http://$hostAddr:${whelkServerPort()}"
                        val record = identity.body("$hub/${whelkServerIdentityPath()}")
                        if (record != null && isWhelkServerAnswer(record)) {
                            Candidate(
                                name = "Whelk Server ($hostAddr:${whelkServerPort()})",
                                baseUrl = hub,
                                kind = KIND_WHELK_SERVER,
                            )
                        } else {
                            null
                        }
                    }
                }
            probes.awaitAll().filterNotNull()
        }

    val lanIdentity: Identity =
        Identity { url ->
            var connection: HttpURLConnection? = null
            try {
                connection =
                    HttpConnections.open(
                        url = url,
                        method = "GET",
                        readTimeoutMillis = 500,
                        connectTimeoutMillis = 500,
                    )
                val status = connection.responseCode
                val stream = if (status in 200..299) connection.inputStream else connection.errorStream
                stream?.readBytes()?.decodeToString().orEmpty()
            } catch (error: Exception) {
                null
            } finally {
                connection?.disconnect()
            }
        }

    val httpIdentity: Identity =
        Identity { url ->
            var connection: HttpURLConnection? = null
            try {
                connection =
                    HttpConnections.open(
                        url = url,
                        method = "GET",
                        readTimeoutMillis = PATIENCE_MILLIS,
                        connectTimeoutMillis = PATIENCE_MILLIS,
                    )
                val status = connection.responseCode
                val stream = if (status in 200..299) connection.inputStream else connection.errorStream
                stream?.readBytes()?.decodeToString().orEmpty()
            } catch (error: Exception) {
                null
            } finally {
                connection?.disconnect()
            }
        }

    val httpProbe: Probe =
        Probe { url ->
            var connection: HttpURLConnection? = null
            try {
                connection =
                    HttpConnections.open(
                        url = url,
                        method = "GET",
                        readTimeoutMillis = PATIENCE_MILLIS,
                        connectTimeoutMillis = PATIENCE_MILLIS,
                    )
                connection.responseCode in 200..299
            } catch (error: Exception) {
                false
            } finally {
                connection?.disconnect()
            }
        }
}
