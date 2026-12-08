package app.whelk.core.sync

import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.SyncClient
import app.whelk.core.storage.SecretStore
import app.whelk.core.storage.ServerConfig
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.syncRoute
import uniffi.whelk_core.syncSpaceId
import java.net.InetSocketAddress

class SyncEngineTest {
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

    @Test
    fun a_conversation_pushes_sealed_and_pulls_back_its_plaintext_and_ids() {
        val server = segmentServer()
        try {
            val base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}")
            val engine = SyncEngine(SyncClient(secrets))
            val key = ByteArray(32) { 7 }
            runBlocking {
                engine.push(
                    base,
                    key,
                    "c1",
                    "dev-a",
                    listOf(1L to "hello".toByteArray(), 2L to "world".toByteArray()),
                )
                val (opened, next) = engine.pull(base, key, 0)
                assertEquals(2L, next)
                assertEquals(2, opened.size)
                assertEquals("c1", opened[0].conversation)
                assertEquals("dev-a", opened[0].device)
                assertEquals("hello", opened[0].plaintext.decodeToString())
                assertEquals("world", opened[1].plaintext.decodeToString())
            }
        } finally {
            server.stop(0)
        }
    }

    @Test
    fun a_segment_that_does_not_open_is_skipped_not_fatal() {
        val server = segmentServer()
        try {
            val base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}")
            val transport = SyncClient(secrets)
            val engine = SyncEngine(transport)
            val key = ByteArray(32) { 1 }
            runBlocking {
                engine.push(base, key, "c1", "dev-a", listOf(1L to "real".toByteArray()))
                val space = syncSpaceId(key)!!
                val route = syncRoute(key, "c1", "dev-a")!!
                transport.postSegment(
                    base,
                    space,
                    route.conversationTag,
                    route.deviceTag,
                    2,
                    "not sealed".toByteArray(),
                )
                val (opened, next) = engine.pull(base, key, 0)
                assertEquals(2L, next)
                assertEquals(1, opened.size)
                assertEquals("real", opened[0].plaintext.decodeToString())
            }
        } finally {
            server.stop(0)
        }
    }

    private fun numbered(count: Long) = (1L..count).map { it to "event $it".toByteArray() }

    @Test
    fun twelve_hundred_events_go_up_in_three_requests() {
        val posts = mutableListOf<String>()
        val server = segmentServer(posts = posts)
        try {
            val base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}")
            val engine = SyncEngine(SyncClient(secrets))
            val key = ByteArray(32) { 4 }
            runBlocking {
                engine.push(base, key, "c1", "dev-a", numbered(1_200))
                assertEquals(listOf("batch", "batch", "batch"), posts)
                val (opened, _) = engine.pull(base, key, 0)
                assertEquals(1_200, opened.size)
                assertEquals("event 1", opened[0].plaintext.decodeToString())
            }
        } finally {
            server.stop(0)
        }
    }

    @Test
    fun a_server_without_the_batch_route_gets_one_post_per_segment() {
        val posts = mutableListOf<String>()
        val server = segmentServer(batchRoute = false, posts = posts)
        try {
            val base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}")
            val engine = SyncEngine(SyncClient(secrets))
            val key = ByteArray(32) { 4 }
            runBlocking {
                engine.push(base, key, "c1", "dev-a", numbered(3))
                assertEquals(listOf("batch", "segments", "segments", "segments"), posts)
                val (opened, _) = engine.pull(base, key, 0)
                assertEquals(listOf(1L, 2L, 3L), opened.map { it.seq })
            }
        } finally {
            server.stop(0)
        }
    }

    @Test
    fun a_key_of_the_wrong_length_is_rejected() {
        val base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:1")
        val engine = SyncEngine(SyncClient(secrets))
        assertThrows(SyncKeyInvalidException::class.java) {
            runBlocking { engine.push(base, ByteArray(3), "c1", "dev-a", listOf(1L to "x".toByteArray())) }
        }
    }

    @Test
    fun a_fresh_space_reads_empty() {
        val server = segmentServer()
        try {
            val base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}")
            val engine = SyncEngine(SyncClient(secrets))
            runBlocking {
                val (opened, next) = engine.pull(base, ByteArray(32) { 5 }, 0)
                assertTrue(opened.isEmpty())
                assertEquals(0L, next)
            }
        } finally {
            server.stop(0)
        }
    }

    @Test
    fun a_transport_refusal_propagates() {
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { exchange -> respond(exchange, 500, """{"error":"boom"}""") }
        server.start()
        try {
            val base = ServerConfig(name = "t", baseUrl = "http://127.0.0.1:${server.address.port}")
            val engine = SyncEngine(SyncClient(secrets))
            assertThrows(AdapterException::class.java) {
                runBlocking { engine.pull(base, ByteArray(32) { 7 }, 0) }
            }
        } finally {
            server.stop(0)
        }
    }
}
