package app.whelk.core.adapter

import android.content.ContextWrapper
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import java.net.InetSocketAddress
import java.util.concurrent.CopyOnWriteArrayList

class HubPromptIdTest {
    private fun sentMessageIds(send: suspend (WhelkHubAdapter) -> Unit): List<String?> {
        val bodies = CopyOnWriteArrayList<String>()
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { exchange ->
            bodies += exchange.requestBody.readBytes().decodeToString()
            val bytes = """{"ok":true}""".encodeToByteArray()
            exchange.sendResponseHeaders(200, bytes.size.toLong())
            exchange.responseBody.use { it.write(bytes) }
        }
        server.start()
        try {
            val adapter =
                WhelkHubAdapter(
                    context = ContextWrapper(null),
                    baseUrl = "http://127.0.0.1:${server.address.port}",
                    bearerToken = "lease",
                    member = null,
                )
            runBlocking { send(adapter) }
        } finally {
            server.stop(0)
        }
        return bodies.map {
            Json
                .parseToJsonElement(it)
                .jsonObject["message_id"]
                ?.jsonPrimitive
                ?.content
        }
    }

    @Test
    fun a_turn_names_its_prompt_with_the_local_message_id() {
        val ids = sentMessageIds { it.sendMessage("s1", "fix it", messageId = "m-local-1") }
        assertEquals(listOf("m-local-1"), ids)
    }

    @Test
    fun a_follow_up_names_its_prompt_with_its_queue_id() {
        val ids = sentMessageIds { it.sendMessage("s1", "and then", queueId = "q-9") }
        assertEquals(listOf("q-9"), ids)
    }
}
