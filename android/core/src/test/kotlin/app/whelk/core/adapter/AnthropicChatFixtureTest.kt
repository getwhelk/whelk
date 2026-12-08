package app.whelk.core.adapter

import app.whelk.core.event.Role
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.whelk_core.AnthropicStreamDecoder
import uniffi.whelk_core.AnthropicWireTurn
import uniffi.whelk_core.anthropicChatRequest
import uniffi.whelk_core.anthropicFailureErrorJson
import uniffi.whelk_core.anthropicModelsFromBody
import uniffi.whelk_core.anthropicModelsRequest
import uniffi.whelk_core.reasoningEffortFromWire

class AnthropicChatFixtureTest {
    private val fixture = WireFixtures.load("anthropic-chat.json")

    private fun cases(key: String) = fixture.getValue(key).jsonArray.map { it.jsonObject }

    private fun message(value: JsonObject) =
        ChatMessage(
            role = Role.entries.first { it.wire == value.text("role") },
            content = value.text("content")!!,
            attachments =
                value.getValue("images").jsonArray.map {
                    MessageAttachment(
                        kind = MessageAttachment.Kind.IMAGE,
                        mimeType = it.jsonObject.text("media_type")!!,
                        base64 = it.jsonObject.text("base64")!!,
                    )
                },
        )

    @Test
    fun `every request builds as the fixture says`() {
        val chats = cases("chat_requests")
        assertEquals(6, chats.size)
        for (case in chats) {
            val turn = case.getValue("turn").jsonObject
            val built =
                anthropicChatRequest(
                    AnthropicWireTurn(
                        baseUrl = turn.text("base_url")!!,
                        apiKey = turn.text("api_key"),
                        promptCaching = turn.getValue("prompt_caching").jsonPrimitive.boolean,
                        model = turn.text("model")!!,
                        systemPrompt = turn.text("system_prompt"),
                        messages =
                            turn.getValue("messages").jsonArray.map {
                                AnthropicCompatAdapter.wireMessage(message(it.jsonObject))
                            },
                        maxTokens = turn["max_tokens"]?.jsonPrimitive?.intOrNull?.toLong(),
                        reasoningEffort = turn.text("reasoning_effort")?.let(::reasoningEffortFromWire),
                    ),
                )
            assertEquals(case.text("name"), case["expected"], WireFixtures.json(built))
        }
        for (case in cases("models_requests")) {
            val built = anthropicModelsRequest(case.text("base_url")!!, case.text("api_key"))
            assertEquals(case["expected"], WireFixtures.json(built))
        }
    }

    @Test
    fun `every model list reads as the fixture says`() {
        for (case in cases("model_lists")) {
            val listed =
                anthropicModelsFromBody(case.text("body")!!.encodeToByteArray())?.map(OpenAICompatAdapter::modelInfo)
            val got =
                listed?.let { models ->
                    JsonArray(
                        models.map {
                            JsonObject(
                                mapOf(
                                    "id" to JsonPrimitive(it.id),
                                    "owned_by" to JsonPrimitive(it.ownedBy),
                                    "exposure" to JsonPrimitive(it.exposure?.name?.lowercase()),
                                ),
                            )
                        },
                    )
                } ?: JsonNull
            assertEquals(case["expected"], got)
        }
    }

    @Test
    fun `every failure keeps the reason the fixture names`() {
        val failures = cases("failures")
        assertEquals(9, failures.size)
        failures.forEach { WireFixtures.assertFailure(it, ::anthropicFailureErrorJson) }
    }

    @Test
    fun `every turn ends as the fixture says`() {
        val endings = cases("endings")
        assertEquals(5, endings.size)
        for (case in endings) {
            val decoder = AnthropicStreamDecoder("a-1", "m")
            val events =
                (decoder.push(case.text("stream")!!.encodeToByteArray()) + decoder.endOfStream())
                    .map { Json.parseToJsonElement(it).jsonObject }
            decoder.close()

            fun first(
                type: String,
                key: String,
            ): JsonElement = events.firstOrNull { it.text("type") == type }?.get(key) ?: JsonNull
            val name = case.text("name")
            assertEquals(name, case["expected_error"], first("error", "message_key"))
            assertEquals(name, case["expected_stop"], first("message_end", "stop_reason"))
            assertEquals(name, "done", events.last().text("type"))
        }
    }
}
