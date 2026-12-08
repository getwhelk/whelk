package app.whelk.core.adapter

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import uniffi.whelk_core.ChatFailure
import uniffi.whelk_core.TransportFailure
import uniffi.whelk_core.WireRequest
import java.io.File

internal fun JsonObject.text(key: String) = this[key]?.jsonPrimitive?.contentOrNull

internal object WireFixtures {
    fun load(name: String): JsonObject =
        File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/$name").let { file ->
            assertTrue("the shared fixture is not at ${file.absolutePath}", file.exists())
            Json.parseToJsonElement(file.readText()).jsonObject
        }

    fun json(request: WireRequest?): JsonElement {
        request ?: return JsonNull
        val fields =
            mutableMapOf(
                "url" to JsonPrimitive(request.url),
                "method" to JsonPrimitive(request.method),
                "headers" to JsonObject(request.headers.associate { it.name to JsonPrimitive(it.value) }),
            )
        request.body?.let { fields["body"] = Json.parseToJsonElement(it) }
        return JsonObject(fields)
    }

    fun kind(wire: String) = TransportFailure.entries.first { it.name.lowercase() == wire }

    private fun failure(value: JsonObject): ChatFailure {
        val (name, element) = value.entries.single()
        val fields = element.jsonObject
        return when (name) {
            "http" ->
                ChatFailure.Http(
                    status =
                        fields
                            .getValue("status")
                            .jsonPrimitive.int
                            .toUShort(),
                    body = fields.text("body")!!.encodeToByteArray(),
                    retryAfter = fields.text("retry_after"),
                    nowSeconds = fields["now_seconds"]?.jsonPrimitive?.long ?: 0,
                )
            "transport" -> ChatFailure.Transport(kind(fields.text("kind")!!), fields.text("detail")!!)
            "connectivity_timeout" ->
                ChatFailure.ConnectivityTimeout(
                    fields
                        .getValue("seconds")
                        .jsonPrimitive.int
                        .toUInt(),
                )
            "invalid_base_url" -> ChatFailure.InvalidBaseUrl(fields.text("raw")!!)
            else -> ChatFailure.Unclassified(fields.text("detail")!!)
        }
    }

    fun assertFailure(
        case: JsonObject,
        classify: (ChatFailure, String?, UInt) -> String,
    ) {
        val attempts =
            case
                .getValue("attempts")
                .jsonPrimitive.int
                .toUInt()
        val got = Json.parseToJsonElement(classify(failure(case.getValue("failure").jsonObject), "a-1", attempts))
        val expected = JsonObject(case.getValue("expected").jsonObject + ("message_id" to JsonPrimitive("a-1")))
        assertEquals("${case["failure"]}", expected, JsonObject(got.jsonObject - "message"))
    }
}
