package app.whelk

import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.ui.chat.ChangesController
import app.whelk.ui.chat.ChangesPane
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.InetAddress
import java.net.ServerSocket
import java.net.URLDecoder
import java.util.Collections
import kotlin.concurrent.thread

class ChangesPaneTest {
    @get:Rule val compose = createComposeRule()

    private val seen = Collections.synchronizedList(mutableListOf<Pair<String, String>>())
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private lateinit var server: ServerSocket

    @Before
    fun setUp() {
        server = ServerSocket(0, 0, InetAddress.getByName("127.0.0.1"))
        thread(isDaemon = true) {
            while (!server.isClosed) {
                val socket = runCatching { server.accept() }.getOrNull() ?: break
                socket.use { runCatching { answer(it) } }
            }
        }
    }

    @After
    fun tearDown() {
        scope.cancel()
        server.close()
    }

    private fun set(staged: Boolean) =
        """{"branch":"feature/changes","repo":"owner/name","files":[""" +
            """{"path":"src/a b.rs","status":"modified","staged":$staged,"unstaged":${!staged}}]}"""

    private fun answer(socket: java.net.Socket) {
        val reader = BufferedReader(InputStreamReader(socket.getInputStream()))
        val (method, target) = reader.readLine().split(" ").let { it[0] to it[1] }
        var chunked = false
        while (true) {
            val header = reader.readLine() ?: break
            if (header.isEmpty()) break
            if (header.equals("Transfer-Encoding: chunked", ignoreCase = true)) chunked = true
        }
        val body = if (chunked) readChunked(reader) else ""
        seen.add("$method ${URLDecoder.decode(target, "UTF-8")}" to body)
        val reply =
            when ("$method ${target.substringBefore('?')}") {
                "GET /session/s1/changes" -> set(false)
                "GET /session/s1/changes/diff" ->
                    """{"path":"src/a b.rs","patch":"--- a/src/a b.rs\n+++ b/src/a b.rs\n@@ -1 +1 @@\n-old\n+new\n"}"""
                "GET /session/s1/changes/refs" ->
                    """{"refs":[{"name":"feature/changes","kind":"branch","current":true},""" +
                        """{"name":"main","kind":"branch","current":false}]}"""
                "POST /session/s1/changes/stage" -> set(true)
                "POST /session/s1/changes/reject-hunk" -> set(false)
                "POST /session/s1/changes/switch-ref" -> set(false)
                "POST /session/s1/changes/pr" -> """{"pr":"https://github.com/owner/name/pull/7"}"""
                else -> """{"error":"no such route"}"""
            }
        val bytes = reply.encodeToByteArray()
        socket.getOutputStream().apply {
            write(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
                    .encodeToByteArray(),
            )
            write(bytes)
            flush()
        }
    }

    private fun readChunked(reader: BufferedReader): String =
        buildString {
            while (true) {
                val size =
                    reader
                        .readLine()
                        .substringBefore(';')
                        .trim()
                        .toInt(16)
                if (size == 0) break
                append(readExactly(reader, size))
                reader.readLine()
            }
        }

    private fun readExactly(
        reader: BufferedReader,
        count: Int,
    ): String {
        val buffer = CharArray(count)
        var filled = 0
        while (filled < count) {
            val read = reader.read(buffer, filled, count - filled)
            if (read < 0) break
            filled += read
        }
        return buffer.concatToString(0, filled)
    }

    @Test
    fun thePaneStagesAFileAndOpensAPullRequestThroughTheServer() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val hub = WhelkHubAdapter(context, "http://127.0.0.1:${server.localPort}", "t")
        val controller = ChangesController(scope, context) { hub to "s1" }
        compose.setContent { WhelkTheme { ChangesPane(controller, onDone = {}) } }
        controller.load()

        compose.waitUntil(5_000) { controller.ui.value.rows.size == 2 }
        compose.onNodeWithTag("stage-src/a b.rs").performClick()
        compose.waitUntil(5_000) {
            controller.ui.value.rows
                .getOrNull(1)
                ?.stage == uniffi.whelk_core.StageState.STAGED
        }
        val staged = seen.first { it.first == "POST /session/s1/changes/stage" }
        assertEquals("""{"path":"src/a b.rs"}""", staged.second)

        compose.onNodeWithTag("open-pr-button").performClick()
        compose.waitUntil(5_000) {
            controller.ui.value.status
                ?.contains("/pull/7") == true
        }
        compose.onNodeWithText("https://github.com/owner/name/pull/7").assertExists()
    }

    @Test
    fun thePaneRejectsAHunkThroughTheServer() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val hub = WhelkHubAdapter(context, "http://127.0.0.1:${server.localPort}", "t")
        val controller = ChangesController(scope, context) { hub to "s1" }
        compose.setContent { WhelkTheme { ChangesPane(controller, onDone = {}) } }
        controller.load()

        compose.waitUntil(5_000) { controller.ui.value.rows.size == 2 }
        compose.onNodeWithTag("change-src/a b.rs").performClick()
        compose.waitUntil(5_000) { controller.ui.value.diff != null }
        compose.onNodeWithTag("reject-hunk-0").performClick()
        compose.waitUntil(5_000) {
            seen.any { it.first == "POST /session/s1/changes/reject-hunk" }
        }
        val rejected = seen.first { it.first == "POST /session/s1/changes/reject-hunk" }.second
        assertTrue(rejected, rejected.contains("\"path\":\"src/a b.rs\""))
        assertTrue(rejected, rejected.contains("\"hunk\":\"0\""))
    }

    @Test
    fun thePaneSwitchesABranchThroughTheServer() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val hub = WhelkHubAdapter(context, "http://127.0.0.1:${server.localPort}", "t")
        val controller = ChangesController(scope, context) { hub to "s1" }
        compose.setContent { WhelkTheme { ChangesPane(controller, onDone = {}) } }
        controller.load()

        compose.waitUntil(5_000) { controller.ui.value.refs.size == 2 }
        compose.onNodeWithTag("switch-ref-main").performClick()
        compose.waitUntil(5_000) {
            seen.any { it.first == "POST /session/s1/changes/switch-ref" }
        }
        val switched = seen.first { it.first == "POST /session/s1/changes/switch-ref" }.second
        assertTrue(switched, switched.contains("\"ref\":\"main\""))
    }
}
