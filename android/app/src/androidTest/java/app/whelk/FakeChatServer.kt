package app.whelk

import androidx.compose.ui.test.junit4.ComposeTestRule
import app.whelk.core.event.Channel
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.StopReason
import kotlinx.coroutines.runBlocking
import java.io.BufferedInputStream
import java.io.Closeable
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.Semaphore
import kotlin.concurrent.thread

class FakeChatServer(
    private val model: String,
) : Closeable {
    private val words = (1..24).map { "word$it " }
    private val server = ServerSocket(0, 0, InetAddress.getByName("127.0.0.1"))
    val started = Semaphore(0)
    val finished = Semaphore(0)
    val reply = words.joinToString("")
    val baseUrl = "http://127.0.0.1:${server.localPort}"

    init {
        thread(isDaemon = true) {
            while (!server.isClosed) {
                val socket = runCatching { server.accept() }.getOrNull() ?: break
                thread(isDaemon = true) { socket.use { runCatching { answer(it) } } }
            }
        }
    }

    override fun close() = server.close()

    private fun answer(socket: Socket) {
        val input = BufferedInputStream(socket.getInputStream())
        val request = readRequest(input)
        val output = socket.getOutputStream()
        if (request.first == "POST" && request.second.contains("\"stream\":true")) {
            output.write(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n".encodeToByteArray(),
            )
            output.flush()
            try {
                words.forEachIndexed { index, word ->
                    output.write(chunk("{\"content\":\"$word\"}", null))
                    output.flush()
                    if (index == 0) started.release()
                    Thread.sleep(250)
                }
                output.write(chunk("{}", "\"stop\""))
                output.write("data: [DONE]\n\n".encodeToByteArray())
                output.flush()
            } finally {
                finished.release()
            }
            return
        }
        val body =
            if (request.first == "POST") {
                "{\"choices\":[{\"index\":0,\"message\":{\"role\":\"assistant\",\"content\":\"Words\"},\"finish_reason\":\"stop\"}]}"
            } else {
                "{\"data\":[{\"id\":\"$model\"}]}"
            }
        val bytes = body.encodeToByteArray()
        output.write(
            (
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n" +
                    "Content-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
            ).encodeToByteArray(),
        )
        output.write(bytes)
        output.flush()
    }

    private fun chunk(
        delta: String,
        finish: String?,
    ): ByteArray =
        (
            "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"$model\"," +
                "\"choices\":[{\"index\":0,\"delta\":$delta,\"finish_reason\":${finish ?: "null"}}]}\n\n"
        ).encodeToByteArray()

    private fun readRequest(input: InputStream): Pair<String, String> {
        val method = readLine(input).substringBefore(" ")
        var length = 0
        var chunked = false
        while (true) {
            val header = readLine(input)
            if (header.isEmpty()) break
            val (name, value) = header.split(":", limit = 2).map { it.trim() }
            if (name.equals("Content-Length", ignoreCase = true)) length = value.toInt()
            if (name.equals("Transfer-Encoding", ignoreCase = true)) chunked = value.contains("chunked")
        }
        if (!chunked) return method to readExactly(input, length).decodeToString()
        val body = StringBuilder()
        while (true) {
            val size = readLine(input).substringBefore(";").trim().toInt(16)
            if (size == 0) break
            body.append(readExactly(input, size).decodeToString())
            readLine(input)
        }
        return method to body.toString()
    }

    private fun readExactly(
        input: InputStream,
        length: Int,
    ): ByteArray {
        val bytes = ByteArray(length)
        var read = 0
        while (read < length) {
            val count = input.read(bytes, read, length - read)
            if (count < 0) break
            read += count
        }
        return bytes
    }

    private fun readLine(input: InputStream): String {
        val line = StringBuilder()
        while (true) {
            val byte = input.read()
            if (byte < 0 || byte == '\n'.code) break
            if (byte != '\r'.code) line.append(byte.toChar())
        }
        return line.toString()
    }
}

fun waitForReply(
    compose: ComposeTestRule,
    container: AppContainer,
    conversationId: String,
): Pair<String, StopReason?> {
    val deadline = System.currentTimeMillis() + 15_000
    var reply: Pair<String, StopReason?> = "" to null
    while (System.currentTimeMillis() < deadline) {
        reply = runBlocking { readReply(container, conversationId) }
        if (reply.second != null) return reply
        compose.waitForIdle()
        Thread.sleep(250)
    }
    return reply
}

private suspend fun readReply(
    container: AppContainer,
    conversationId: String,
): Pair<String, StopReason?> {
    val events = container.conversations.timedEvents(conversationId).map { it.second }
    val answer =
        events
            .filterIsInstance<SessionEvent.Start>()
            .lastOrNull { it.payload.role == Role.ASSISTANT }
            ?.payload
            ?.messageId ?: return "" to null
    val text =
        events
            .filterIsInstance<SessionEvent.Delta>()
            .filter { it.payload.messageId == answer && it.payload.channel == Channel.TEXT }
            .joinToString("") { it.payload.text }
    val end =
        events
            .filterIsInstance<SessionEvent.End>()
            .lastOrNull { it.payload.messageId == answer }
            ?.payload
            ?.stopReason
    return text to end
}
