package app.whelk

import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.storage.InMemorySecretStore
import app.whelk.ui.AgentDetailsScreen
import app.whelk.ui.AgentListScreen
import app.whelk.ui.theme.WhelkTheme
import org.junit.After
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

class AgentScreensTest {
    @get:Rule val compose = createComposeRule()

    private val seen = Collections.synchronizedList(mutableListOf<Pair<String, String>>())
    private lateinit var server: ServerSocket

    @Volatile private var seededMemoryPresent = true

    @Volatile private var addedMemoryPresent = false

    @Volatile private var habitPaused = false

    private val tuck =
        """{"id":"tuck","name":"Tuck","mascot":"crab","soul":"Be careful.",""" +
            """"workspaces":[],"created_at":1700000000,"updated_at":1700000001}"""

    private val scout =
        """{"id":"scout","name":"Scout","mascot":"","soul":"",""" +
            """"workspaces":[],"created_at":1700000002,"updated_at":1700000003}"""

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
        server.close()
    }

    private fun memoryBody(): String {
        val entries = mutableListOf<String>()
        if (addedMemoryPresent) {
            entries.add("""{"id":2,"text":"Remember the tide","tags":[],"created_at":1700000200}""")
        }
        if (seededMemoryPresent) {
            entries.add(
                """{"id":1,"text":"Prefers rebase over merge.","tags":[],"created_at":1700000100}""",
            )
        }
        return """{"entries":[${entries.joinToString(",")}]}"""
    }

    private fun habitBody(): String =
        """{"id":"morning","agent":"tuck","prompt":"what is due",""" +
            """"cadence":{"every":"daily","minute_of_day":480},"offset_minutes":0,""" +
            """"paused":$habitPaused,"created_at":1700000050,"last_run_at":1700086400,""" +
            """"last_outcome":"posted"}"""

    private fun answer(socket: java.net.Socket) {
        val reader = BufferedReader(InputStreamReader(socket.getInputStream()))
        val (method, target) = reader.readLine().split(" ").let { it[0] to it[1] }
        var chunked = false
        var length = 0
        while (true) {
            val header = reader.readLine() ?: break
            if (header.isEmpty()) break
            if (header.equals("Transfer-Encoding: chunked", ignoreCase = true)) chunked = true
            if (header.startsWith("Content-Length:", ignoreCase = true)) {
                length = header.substringAfter(':').trim().toIntOrNull() ?: 0
            }
        }
        val body =
            when {
                chunked -> readChunked(reader)
                length > 0 -> readExactly(reader, length)
                else -> ""
            }
        val route = "$method ${target.substringBefore('?')}"
        seen.add("$method ${URLDecoder.decode(target, "UTF-8")}" to body)
        val reply =
            when (route) {
                "GET /agents" -> """{"agents":[$tuck,$scout]}"""
                "GET /agents/tuck" -> tuck
                "GET /agents/tuck/memory" -> memoryBody()
                "POST /agents/tuck/memory" -> {
                    addedMemoryPresent = true
                    """{"id":2,"text":"Remember the tide","tags":[],"created_at":1700000200}"""
                }
                "DELETE /agents/tuck/memory/1" -> {
                    seededMemoryPresent = false
                    """{"removed":[1]}"""
                }
                "GET /agents/tuck/habits" -> """{"habits":[${habitBody()}]}"""
                "POST /agents/tuck/habits/morning/pause" -> {
                    habitPaused = body.contains("true")
                    habitBody()
                }
                "POST /agents/tuck/habits/morning/run" -> """{"ok":true}"""
                "DELETE /agents/tuck/habits/morning" -> "{}"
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

    private fun baseUrl(): String = "http://127.0.0.1:${server.localPort}"

    @Test
    fun theListRendersTheSeededAgentFromTheServer() {
        val secrets = InMemorySecretStore()
        compose.setContent {
            WhelkTheme {
                AgentListScreen(
                    baseUrl = baseUrl(),
                    serverId = "s1",
                    secrets = secrets,
                    onOpenAgent = {},
                    onBack = {},
                )
            }
        }

        compose.waitUntil(5_000) {
            compose.onAllNodesWithTag("agent-row-tuck").fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNodeWithTag("agent-row-tuck").assertExists()
        assertTrue(seen.any { it.first == "GET /agents" })
    }

    @Test
    fun theDetailsDriveMemoryAddForgetAndHabitPauseBothDirections() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val resume = context.getString(R.string.agent_habit_resume)
        val pause = context.getString(R.string.agent_habit_pause)
        val secrets = InMemorySecretStore()
        compose.setContent {
            WhelkTheme {
                AgentDetailsScreen(
                    baseUrl = baseUrl(),
                    serverId = "s1",
                    agentId = "tuck",
                    secrets = secrets,
                    onBack = {},
                )
            }
        }

        compose.waitUntil(5_000) {
            compose.onAllNodesWithText("Prefers rebase over merge.").fetchSemanticsNodes().isNotEmpty()
        }

        compose.onNodeWithTag("agent-memory-new").performTextInput("Remember the tide")
        compose.onNodeWithTag("agent-memory-add").performScrollTo().performClick()
        compose.waitUntil(5_000) {
            compose.onAllNodesWithText("Remember the tide").fetchSemanticsNodes().isNotEmpty()
        }

        compose.onNodeWithTag("agent-memory-forget-1").performScrollTo().performClick()
        compose.waitUntil(5_000) {
            compose.onAllNodesWithText("Prefers rebase over merge.").fetchSemanticsNodes().isEmpty()
        }

        compose.onNodeWithTag("agent-habit-pause-morning").performScrollTo().performClick()
        compose.waitUntil(5_000) {
            compose.onAllNodesWithText(resume).fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNodeWithTag("agent-habit-pause-morning").performScrollTo().performClick()
        compose.waitUntil(5_000) {
            compose.onAllNodesWithText(pause).fetchSemanticsNodes().isNotEmpty()
        }

        val pauses = seen.filter { it.first == "POST /agents/tuck/habits/morning/pause" }
        assertTrue(pauses.any { it.second.contains("true") })
        assertTrue(pauses.any { it.second.contains("false") })
    }

    @Test
    fun theListShowsTheErrorStateWhenTheServerIsUnreachable() {
        val secrets = InMemorySecretStore()
        val deadPort = server.localPort
        server.close()
        compose.setContent {
            WhelkTheme {
                AgentListScreen(
                    baseUrl = "http://127.0.0.1:$deadPort",
                    serverId = "s1",
                    secrets = secrets,
                    onOpenAgent = {},
                    onBack = {},
                )
            }
        }

        compose.waitUntil(10_000) {
            compose.onAllNodesWithTag("agents-error").fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNodeWithTag("agents-error").assertExists()
    }
}
