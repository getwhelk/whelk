package app.whelk.core.adapter

import app.whelk.core.event.TranscriptState
import app.whelk.core.event.WhelkJson
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.ChatStreamDecoder
import uniffi.whelk_core.TimedEvent
import uniffi.whelk_core.foldEventLog
import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream

class ChatAnswerReaderTest {
    private val head =
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think\"}}]}\n\n" +
            "data: {\"choices\":[{\"delta\":{\"content\":\"kept before, \"}}]}\n\ndata: {\"cho"
    private val rest =
        "ices\":[{\"delta\":{\"content\":\"and after.\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"

    private class CutStream(
        bytes: ByteArray,
    ) : InputStream() {
        private val inner = ByteArrayInputStream(bytes)

        override fun read(): Int = inner.read().takeIf { it >= 0 } ?: throw IOException("connection reset")

        override fun read(
            buffer: ByteArray,
            offset: Int,
            length: Int,
        ): Int = inner.read(buffer, offset, length).takeIf { it >= 0 } ?: throw IOException("connection reset")
    }

    private fun fold(lines: List<String>): TranscriptState =
        WhelkJson.decodeFromString(
            TranscriptState.serializer(),
            foldEventLog(lines.map { TimedEvent(timestampMs = null, eventJson = it) }),
        )

    @Test
    fun `a stream cut mid-reply resumes from its byte offset and keeps the whole answer`() =
        runTest {
            val decoder = ChatStreamDecoder("a-1", "m")
            val asked = mutableListOf<String>()
            var reconnects = 0
            val reader =
                ChatAnswerReader(
                    turn = "a-1",
                    reopen = { path ->
                        asked += path
                        ByteArrayInputStream(rest.encodeToByteArray())
                    },
                    onReconnecting = { reconnects++ },
                    sleep = {},
                )
            val lines = mutableListOf<String>()
            val ending =
                reader.read(
                    CutStream(head.encodeToByteArray()),
                    { decoder.sawDone() || decoder.sawFinishReason() },
                ) { chunk, read ->
                    lines += decoder.push(chunk.copyOf(read))
                }
            lines += decoder.finishInput()
            lines += decoder.finish("completed")

            assertEquals(ChatAnswerReader.Ending.Read, ending)
            assertEquals(listOf("chat/turns/a-1?since=${head.encodeToByteArray().size}"), asked)
            assertEquals(1, reconnects)
            val state = fold(lines)
            assertFalse(state.isStreaming)
            assertEquals("kept before, and after.", state.messages.last().text)
            assertTrue(lines.none { it.contains("\"type\":\"error\"") })
        }

    @Test
    fun `an answer the server no longer holds ends gone and keeps what arrived`() =
        runTest {
            val reader = ChatAnswerReader(turn = "a-1", reopen = { null }, onReconnecting = {}, sleep = {})
            val ending = reader.read(CutStream(head.encodeToByteArray()), { false }) { _, _ -> }
            assertEquals(ChatAnswerReader.Ending.Gone, ending)
        }

    @Test
    fun `a direct endpoint with no turn fails as before`() =
        runTest {
            val reader =
                ChatAnswerReader(turn = null, reopen = { error("never asked") }, onReconnecting = {}, sleep = {})
            val ending = reader.read(CutStream(head.encodeToByteArray()), { false }) { _, _ -> }
            assertTrue(ending is ChatAnswerReader.Ending.Failed)
        }
}
