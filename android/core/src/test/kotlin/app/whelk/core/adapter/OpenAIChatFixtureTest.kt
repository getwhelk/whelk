package app.whelk.core.adapter

import app.whelk.core.event.Role
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.whelk_core.ChatWireTurn
import uniffi.whelk_core.chatFailureErrorJson
import uniffi.whelk_core.openaiChatRequest
import uniffi.whelk_core.openaiModelsFromBody
import uniffi.whelk_core.openaiModelsRequest
import uniffi.whelk_core.openaiResumeRequest
import uniffi.whelk_core.reasoningEffortFromWire
import uniffi.whelk_core.transportFailureIsTransient

class OpenAIChatFixtureTest {
    private val fixture = WireFixtures.load("openai-chat.json")

    private fun cases(key: String) = fixture.getValue(key).jsonArray.map { it.jsonObject }

    private fun message(value: JsonObject) =
        ChatMessage(
            role = Role.entries.first { it.wire == value.text("role") },
            content = value.text("content")!!,
            attachments =
                value.getValue("attachments").jsonArray.map {
                    val attachment = it.jsonObject
                    MessageAttachment(
                        kind = MessageAttachment.Kind.entries.first { kind -> kind.wire == attachment.text("kind") },
                        mimeType = attachment.text("mime_type")!!,
                        base64 = attachment.text("base64")!!,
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
                openaiChatRequest(
                    ChatWireTurn(
                        baseUrl = turn.text("base_url")!!,
                        apiKey = turn.text("api_key"),
                        dialect = Dialect.fromWire(turn.text("dialect")!!).wire,
                        conversationId = turn.text("conversation_id"),
                        assistantMessageId = turn.text("assistant_message_id")!!,
                        model = turn.text("model")!!,
                        systemPrompt = turn.text("system_prompt"),
                        messages =
                            turn.getValue("messages").jsonArray.map {
                                OpenAICompatAdapter.wireMessage(message(it.jsonObject))
                            },
                        temperature = turn["temperature"]?.jsonPrimitive?.doubleOrNull,
                        maxTokens = turn["max_tokens"]?.jsonPrimitive?.intOrNull?.toLong(),
                        reasoningEffort = turn.text("reasoning_effort")?.let(::reasoningEffortFromWire),
                    ),
                )
            assertEquals(case.text("name"), case["expected"], WireFixtures.json(built))
        }
        for (case in cases("models_requests")) {
            val built = openaiModelsRequest(case.text("base_url")!!, case.text("api_key"), case.text("dialect")!!)
            assertEquals(case["expected"], WireFixtures.json(built))
        }
        val resume = fixture.getValue("resume_request").jsonObject
        val built =
            openaiResumeRequest(
                resume.text("base_url")!!,
                resume.text("api_key"),
                resume.text("dialect")!!,
                resume.text("path")!!,
            )
        assertEquals(resume["expected"], WireFixtures.json(built))
    }

    @Test
    fun `every model list reads as the fixture says`() {
        for (case in cases("model_lists")) {
            val listed =
                openaiModelsFromBody(case.text("body")!!.encodeToByteArray())?.map(OpenAICompatAdapter::modelInfo)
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
        assertEquals(16, failures.size)
        failures.forEach { WireFixtures.assertFailure(it, ::chatFailureErrorJson) }
        for ((name, transient) in fixture.getValue("transient").jsonObject) {
            assertEquals(name, transient.jsonPrimitive.boolean, transportFailureIsTransient(WireFixtures.kind(name)))
        }
    }
}
