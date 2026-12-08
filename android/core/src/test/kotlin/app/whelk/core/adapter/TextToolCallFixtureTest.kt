package app.whelk.core.adapter

import app.whelk.core.event.Channel
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.WhelkJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.ChatStreamDecoder
import java.io.File

class TextToolCallFixtureTest {
    private val dir = File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/text-tool-calls")

    private fun summarize(
        bytes: ByteArray,
        step: Int,
    ): JsonElement {
        val decoder = ChatStreamDecoder("asst", "qwen3.8-27b-mlx")
        val lines = mutableListOf<String>()
        var at = 0
        while (at < bytes.size) {
            lines += decoder.push(bytes.copyOfRange(at, minOf(at + step, bytes.size)))
            at += step
        }
        lines += decoder.finishInput()
        lines += decoder.finish("completed")
        decoder.close()

        val text = StringBuilder()
        val names = linkedMapOf<String, String>()
        val arguments = mutableMapOf<String, StringBuilder>()
        var stop: JsonElement = JsonNull
        for (line in lines) {
            when (val event = WhelkJson.decodeFromString(SessionEvent.serializer(), line)) {
                is SessionEvent.Delta ->
                    if (event.payload.channel == Channel.TEXT) text.append(event.payload.text)
                is SessionEvent.ToolStart -> names[event.payload.toolCallId] = event.payload.name
                is SessionEvent.ToolUpdate ->
                    arguments
                        .getOrPut(event.payload.toolCallId) { StringBuilder() }
                        .append(event.payload.argumentsFragment)
                is SessionEvent.End ->
                    stop = Json.parseToJsonElement(line).jsonObject.getValue("stop_reason")
                else -> {}
            }
        }
        val calls =
            names.map { (id, name) ->
                JsonObject(
                    mapOf(
                        "name" to JsonPrimitive(name),
                        "arguments" to Json.parseToJsonElement(arguments[id]?.toString() ?: "{}"),
                    ),
                )
            }
        return JsonObject(
            mapOf(
                "text" to JsonPrimitive(text.toString()),
                "tool_calls" to JsonArray(calls),
                "stop_reason" to stop,
            ),
        )
    }

    @Test
    fun `every fixture folds to its golden answer through the core at any chunk size`() {
        val expected = File(dir, "expected.json")
        assertTrue("the shared fixture is not at ${expected.absolutePath}", expected.exists())
        val cases = Json.parseToJsonElement(expected.readText()).jsonObject
        assertEquals(4, cases.size)
        for ((name, want) in cases) {
            val bytes = File(dir, name).readBytes()
            for (step in listOf(bytes.size, 1, 7, 64)) {
                assertEquals("$name at $step bytes", want, summarize(bytes, step))
            }
        }
    }
}
