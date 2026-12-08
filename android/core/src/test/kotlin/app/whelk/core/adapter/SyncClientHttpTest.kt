package app.whelk.core.adapter

import app.whelk.core.storage.SecretStore
import app.whelk.core.storage.ServerConfig
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetSocketAddress
import java.util.Base64

class SyncClientHttpTest {
    private val secrets =
        object : SecretStore {
            override fun apiKey(serverId: String): String? = "tok"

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

    private class Recorded {
        @Volatile var method: String = ""

        @Volatile var path: String = ""

        @Volatile var authorization: String? = null

        @Volatile var body: String = ""
    }

    private fun serve(
        status: Int,
        response: String,
        record: Recorded,
        block: (ServerConfig) -> Unit,
    ) {
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { exchange ->
            record.method = exchange.requestMethod
            record.path = exchange.requestURI.path
            record.authorization = exchange.requestHeaders.getFirst("Authorization")
            record.body = exchange.requestBody.readBytes().decodeToString()
            val bytes = response.encodeToByteArray()
            exchange.sendResponseHeaders(status, if (bytes.isEmpty()) -1 else bytes.size.toLong())
            exchange.responseBody.use { it.write(bytes) }
        }
        server.start()
        try {
            block(ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}"))
        } finally {
            server.stop(0)
        }
    }

    @Test
    fun a_posted_segment_carries_the_opaque_tags_the_bearer_and_base64_sealed_bytes() {
        val record = Recorded()
        val conversation = "1".repeat(64)
        val device = "2".repeat(64)
        val sealed = byteArrayOf(0xDE.toByte(), 0xAD.toByte(), 0xBE.toByte(), 0xEF.toByte())
        serve(201, """{"cursor":0}""", record) { server ->
            val cursor =
                runBlocking {
                    SyncClient(secrets).postSegment(server, "a".repeat(64), conversation, device, 1, sealed)
                }
            assertEquals(0L, cursor)
        }
        assertEquals("POST", record.method)
        assertEquals("/sync/${"a".repeat(64)}/segments", record.path)
        assertEquals("Bearer tok", record.authorization)
        val body = Json.parseToJsonElement(record.body).jsonObject
        assertEquals(conversation, body["conversation"]!!.jsonPrimitive.content)
        assertEquals(device, body["device"]!!.jsonPrimitive.content)
        assertEquals(Base64.getEncoder().encodeToString(sealed), body["sealed"]!!.jsonPrimitive.content)
    }

    @Test
    fun a_slot_reads_back_written_bytes_and_null_when_absent() {
        val written = byteArrayOf(9, 8, 7)
        serve(200, """{"data":"${Base64.getEncoder().encodeToString(written)}"}""", Recorded()) { server ->
            val read = runBlocking { SyncClient(secrets).getSlot(server, "L1", "commitment") }
            assertTrue(written.contentEquals(read))
        }
        serve(200, """{"data":null}""", Recorded()) { server ->
            val empty = runBlocking { SyncClient(secrets).getSlot(server, "L1", "holder") }
            assertNull(empty)
        }
    }

    @Test
    fun a_link_is_created_and_a_slot_is_written_as_base64() {
        serve(201, """{"link":"L1","expires_in":600}""", Recorded()) { server ->
            assertEquals("L1", runBlocking { SyncClient(secrets).createLink(server) })
        }
        val record = Recorded()
        val data = byteArrayOf(1, 2, 3)
        serve(202, "{}", record) { server ->
            runBlocking { SyncClient(secrets).putSlot(server, "L1", "commitment", data) }
        }
        assertEquals("PUT", record.method)
        assertEquals("/sync/links/L1/commitment", record.path)
        val body = Json.parseToJsonElement(record.body).jsonObject
        assertEquals(Base64.getEncoder().encodeToString(data), body["data"]!!.jsonPrimitive.content)
    }

    @Test
    fun a_non_2xx_status_becomes_an_adapter_exception() {
        serve(400, """{"error":"bad space"}""", Recorded()) { server ->
            assertThrows(AdapterException::class.java) {
                runBlocking { SyncClient(secrets).listSegments(server, "a".repeat(64), 0) }
            }
        }
    }
}
