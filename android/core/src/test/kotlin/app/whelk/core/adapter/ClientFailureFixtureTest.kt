package app.whelk.core.adapter

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import org.junit.Assert.assertEquals
import org.junit.Test

class ClientFailureFixtureTest {
    private val fixture = WireFixtures.load("client-failures.json")

    private fun cases(key: String) = fixture.getValue(key).jsonArray.map { it.jsonObject }

    private fun adapterError(value: JsonObject): AdapterError {
        val (kind, raw) = value.entries.single()
        val fields = raw.jsonObject
        return when (kind) {
            "chat" -> chat(fields)
            "not_speaking_sse" -> AdapterError.NotSpeakingSse
            "server_answer_unreadable" -> AdapterError.ServerAnswerUnreadable
            "cleartext_to_public_host" -> AdapterError.CleartextToPublicHost
            "ambiguous_host_literal" -> AdapterError.AmbiguousHostLiteral
            "agent_unreachable" ->
                AdapterError.AgentUnreachable(
                    address = fields.text("address")!!,
                    seconds = fields.getValue("seconds").jsonPrimitive.int,
                    cause = AdapterError.AgentUnreachable.Cause.valueOf(fields.text("cause")!!.uppercase()),
                )
            "protocol_mismatch" ->
                AdapterError.ProtocolMismatch(
                    address = fields.text("address")!!,
                    hub = fields["hub"]?.jsonPrimitive?.intOrNull,
                    client = fields.getValue("client").jsonPrimitive.int,
                )
            "server_refused" -> AdapterError.ServerRefused(fields.text("said")!!)
            "rate_limited" -> AdapterError.RateLimited(fields["resets_at"]?.jsonPrimitive?.longOrNull)
            else -> null
        } ?: error("no Android failure for $kind")
    }

    private fun chat(fields: JsonObject): AdapterError {
        val http = fields.getValue("http").jsonObject
        return AdapterError.Http(http.getValue("status").jsonPrimitive.int, http.text("body"))
    }

    @Test
    fun `every client failure classifies as the fixture says`() {
        val failures = cases("failures")
        assertEquals(17, failures.size)
        val clientOnly = setOf("frame_too_large", "agent_answered_without_session")
        val android =
            failures.filter { case ->
                case
                    .getValue("failure")
                    .jsonObject.keys
                    .single() !in clientOnly
            }
        assertEquals(15, android.size)
        for (case in android) {
            val got = adapterError(case.getValue("failure").jsonObject).coreError("a-1")
            val expected = case.getValue("expected").jsonObject
            val label = "${case["failure"]}"
            assertEquals(label, expected.text("code"), got.code.name.lowercase())
            assertEquals(label, expected.text("message_key"), got.messageKey?.wire)
            assertEquals(label, expected.text("underlying"), got.underlying)
            assertEquals(
                label,
                expected["message_args"]?.jsonObject?.mapValues { it.value.jsonPrimitive.content },
                got.messageArgs,
            )
            assertEquals(label, expected["retry_after"]?.jsonPrimitive?.longOrNull, got.retryAfter)
            assertEquals(label, "a-1", got.messageId)
        }
    }

    @Test
    fun `the server sentence reads each shape a server answers in`() {
        for (case in cases("server_sentences")) {
            assertEquals("${case["body"]}", case.text("said"), serverSentence(case.text("body")))
        }
    }
}
