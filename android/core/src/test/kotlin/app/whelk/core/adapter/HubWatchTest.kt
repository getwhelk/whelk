package app.whelk.core.adapter

import android.content.ContextWrapper
import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetSocketAddress
import java.util.concurrent.CopyOnWriteArrayList

class HubWatchTest {
    private data class Seen(
        val method: String,
        val path: String,
        val query: String?,
        val authorization: String?,
    )

    private fun serve(
        answer: (HttpExchange) -> Pair<Int, String>,
        block: suspend (WhelkHubAdapter, List<Seen>) -> Unit,
    ) {
        val seen = CopyOnWriteArrayList<Seen>()
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { exchange ->
            seen +=
                Seen(
                    exchange.requestMethod,
                    exchange.requestURI.path,
                    exchange.requestURI.query,
                    exchange.requestHeaders.getFirst("Authorization"),
                )
            exchange.requestBody.readBytes()
            val (status, body) = answer(exchange)
            val bytes = body.encodeToByteArray()
            exchange.sendResponseHeaders(status, if (bytes.isEmpty()) -1 else bytes.size.toLong())
            exchange.responseBody.use { it.write(bytes) }
        }
        server.start()
        try {
            val adapter =
                WhelkHubAdapter(
                    context = ContextWrapper(null),
                    baseUrl = "http://127.0.0.1:${server.address.port}",
                    bearerToken = "lease",
                    member = "member",
                )
            runBlocking { block(adapter, seen) }
        } finally {
            server.stop(0)
        }
    }

    @Test
    fun share_posts_to_the_session_and_reads_the_token() =
        serve({ 200 to """{"share":"shr_abc"}""" }) { adapter, seen ->
            assertEquals("shr_abc", adapter.share("s1"))
            assertEquals(Seen("POST", "/session/s1/share", null, "Bearer lease"), seen.single())
        }

    @Test
    fun share_with_no_token_in_the_answer_is_unreadable() =
        serve({ 200 to """{}""" }) { adapter, _ ->
            val refused = runCatching { adapter.share("s1") }.exceptionOrNull()
            assertEquals(AdapterError.ServerAnswerUnreadable, (refused as AdapterException).error)
        }

    @Test
    fun unshare_deletes_the_share_and_reads_revoked() {
        serve({ 200 to """{"revoked":true}""" }) { adapter, seen ->
            assertTrue(adapter.unshare("s1"))
            assertEquals("DELETE", seen.single().method)
            assertEquals("/session/s1/share", seen.single().path)
        }
        serve({ 200 to """{"revoked":false}""" }) { adapter, _ -> assertFalse(adapter.unshare("s1")) }
    }

    @Test
    fun the_watch_summary_reads_the_share_with_the_lease_and_never_the_member() =
        serve({ 403 to """{"error":"forbidden"}""" }) { adapter, seen ->
            val refused = runCatching { adapter.watchSummary("shr_abc") }.exceptionOrNull()
            assertTrue(refused is AdapterException)
            assertEquals(listOf("Bearer lease"), seen.map { it.authorization })
            assertEquals("/watch/shr_abc", seen.single().path)
        }

    @Test
    fun the_watch_summary_carries_the_shared_flag() =
        serve({ 200 to SUMMARY }) { adapter, _ ->
            val summary = adapter.watchSummary("shr_abc")
            assertEquals("s1", summary.sessionId)
            assertEquals("/home/a/whelk", summary.workspace)
            assertTrue(summary.shared)
        }

    @Test
    fun a_revoked_share_ends_the_watch_tail_with_a_404_and_no_member_retry() =
        serve({ 404 to GONE }) { adapter, seen ->
            val refused = runCatching { adapter.watchEvents("shr_abc").toList() }.exceptionOrNull()
            val error = (refused as AdapterException).error
            assertEquals(404, (error as AdapterError.Http).status)
            assertEquals(listOf("Bearer lease"), seen.map { it.authorization })
            assertEquals("/watch/shr_abc/events", seen.single().path)
        }

    @Test
    fun a_refused_watch_tail_does_not_fall_back_to_the_member() =
        serve({ 403 to """{"error":"forbidden"}""" }) { adapter, seen ->
            runCatching { adapter.watchEvents("shr_abc").toList() }
            assertTrue(seen.all { it.authorization == "Bearer lease" })
            assertTrue(seen.all { it.path.startsWith("/watch/") })
        }

    @Test
    fun the_watch_tail_reads_frames_from_the_cursor() =
        serve({ 200 to "id: 4\ndata: $DONE\n\n" }) { adapter, seen ->
            val received = adapter.watchEvents("shr_abc", 3).toList()
            assertEquals(listOf(4L), received.map { it.seq })
            assertEquals("since=3", seen.single().query)
            assertEquals("GET", seen.single().method)
        }

    @Test
    fun parse_revoked_reads_only_a_boolean() {
        assertTrue(WhelkHubAdapter.parseRevoked("""{"revoked":true}"""))
        assertFalse(WhelkHubAdapter.parseRevoked("""{"revoked":"yes"}"""))
        assertFalse(WhelkHubAdapter.parseRevoked("not json"))
    }

    @Test
    fun parse_watch_refuses_a_body_with_no_session() {
        assertThrows(AdapterException::class.java) { WhelkHubAdapter.parseWatch("""{}""") }
    }

    private companion object {
        const val DONE = """{"type":"done"}"""
        const val GONE =
            """{"error":"no session is shared under this link. The owner may have stopped sharing it."}"""
        const val SUMMARY =
            """{"session_id":"s1","workspace":"/home/a/whelk","model":"m","turns":2,"status":"working","shared":true}"""
    }
}
