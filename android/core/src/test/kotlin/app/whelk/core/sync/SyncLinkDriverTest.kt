package app.whelk.core.sync

import app.whelk.core.adapter.SyncClient
import app.whelk.core.storage.SecretStore
import app.whelk.core.storage.ServerConfig
import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import java.net.InetSocketAddress
import java.util.concurrent.ConcurrentHashMap

class SyncLinkDriverTest {
    private val secrets =
        object : SecretStore {
            override fun apiKey(serverId: String): String = "tok"

            override fun seatLeaseToken(): String? = null

            override fun setSeatLeaseToken(token: String?): Boolean = false

            override fun orgLicenseToken(): String? = null

            override fun setOrgLicenseToken(token: String?): Boolean = false

            override fun setApiKey(
                serverId: String,
                key: String,
            ) = Unit

            override fun clearApiKey(serverId: String) = Unit

            override fun secret(account: String): String? = null

            override fun setSecret(
                account: String,
                value: String?,
            ) = Unit
        }

    @Test
    fun two_devices_link_and_move_the_key_showing_one_code() {
        val server = relayServer()
        try {
            val base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}")
            val syncKey = ByteArray(32) { 9 }
            runBlocking {
                val holderDriver = SyncLinkDriver(SyncClient(secrets), base)
                val joinerDriver = SyncLinkDriver(SyncClient(secrets), base)

                val holder = holderDriver.holderOffer()
                val id = holder.id

                val joinerWork =
                    async(Dispatchers.IO) {
                        val joiner = joinerDriver.joinerBegin(id)
                        val code = joinerDriver.joinerCode(joiner)
                        code to joiner
                    }

                val holderCode = holderDriver.holderCode(holder)
                val (joinerCode, joiner) = joinerWork.await()

                assertEquals("both devices show one code", holderCode, joinerCode)
                assertEquals(6, holderCode.length)

                holderDriver.holderDeliver(holder, syncKey)
                val received = joinerDriver.joinerReceive(joiner)
                assertArrayEquals("the joiner recovers the exact sync key", syncKey, received)

                holder.close()
                joiner.close()
            }
        } finally {
            server.stop(0)
        }
    }

    private fun respond(
        exchange: HttpExchange,
        status: Int,
        body: String,
    ) {
        val bytes = body.encodeToByteArray()
        exchange.sendResponseHeaders(status, if (bytes.isEmpty()) -1 else bytes.size.toLong())
        exchange.responseBody.use { it.write(bytes) }
    }

    private fun relayServer(): HttpServer {
        val links = ConcurrentHashMap<String, MutableMap<String, String>>()
        var counter = 0
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { exchange ->
            val parts =
                exchange.requestURI.path
                    .trim('/')
                    .split('/')
            when {
                exchange.requestMethod == "POST" && parts == listOf("sync", "links") -> {
                    val id = "L${counter++}"
                    links[id] = ConcurrentHashMap()
                    respond(exchange, 201, buildJsonObject { put("link", id) }.toString())
                }
                exchange.requestMethod == "PUT" && parts.size == 4 -> {
                    val id = parts[2]
                    val slot = parts[3]
                    val body =
                        Json.parseToJsonElement(exchange.requestBody.readBytes().decodeToString()).jsonObject
                    val slots = links[id]
                    when {
                        slots == null -> respond(exchange, 404, """{"error":"gone"}""")
                        slots.containsKey(slot) -> respond(exchange, 409, """{"error":"written"}""")
                        else -> {
                            slots[slot] = body["data"]!!.jsonPrimitive.content
                            respond(exchange, 202, "{}")
                        }
                    }
                }
                exchange.requestMethod == "GET" && parts.size == 4 -> {
                    val id = parts[2]
                    val slot = parts[3]
                    val slots = links[id]
                    if (slots == null) {
                        respond(exchange, 404, """{"error":"gone"}""")
                    } else {
                        val value = slots[slot]?.let { JsonPrimitive(it) } ?: JsonNull
                        respond(exchange, 200, buildJsonObject { put("data", value) }.toString())
                    }
                }
                else -> respond(exchange, 404, """{"error":"no route"}""")
            }
        }
        server.start()
        return server
    }
}
