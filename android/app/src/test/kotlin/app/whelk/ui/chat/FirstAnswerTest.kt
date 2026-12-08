package app.whelk.ui.chat

import app.whelk.core.event.ErrorCode
import app.whelk.core.event.Role
import app.whelk.core.event.Segment
import app.whelk.core.event.SessionError
import app.whelk.core.event.StopReason
import app.whelk.core.event.TranscriptMessage
import app.whelk.core.event.WhelkJson
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class FirstAnswerTest {
    private fun answer(
        id: String = "a1",
        role: Role = Role.ASSISTANT,
        text: String = "Hello.",
        stop: StopReason? = StopReason.NATURAL,
        error: SessionError? = null,
    ) = TranscriptMessage(
        id = id,
        role = role,
        segments = listOf(Segment.Text(text)),
        stopReason = stop,
        error = error,
    )

    private fun message(answer: JsonObject) =
        answer(
            id = answer.getValue("message_id").jsonPrimitive.content,
            role = WhelkJson.decodeFromJsonElement(Role.serializer(), answer.getValue("role")),
            text = answer.getValue("text").jsonPrimitive.content,
            stop =
                answer.getValue("stop_reason").takeUnless { it is JsonNull }?.let {
                    WhelkJson.decodeFromJsonElement(StopReason.serializer(), it)
                },
            error =
                SessionError(code = ErrorCode.UNKNOWN, message = "x")
                    .takeIf { answer.getValue("failed").jsonPrimitive.boolean },
        )

    @Test
    fun `every shared case gets the same answer as the core`() {
        val cases =
            WhelkJson
                .parseToJsonElement(File("../../whelk-core/tests/fixtures/first_answer.json").readText())
                .jsonArray
        assertTrue(cases.isNotEmpty())
        for (case in cases.map { it.jsonObject }) {
            val found =
                FirstAnswer.toRecord(
                    recorded = case.getValue("recorded").jsonPrimitive.contentOrNull,
                    cloud = case.getValue("cloud").jsonPrimitive.boolean,
                    answer = case.getValue("answer").takeUnless { it is JsonNull }?.let { message(it.jsonObject) },
                )
            assertEquals(
                case.getValue("name").jsonPrimitive.content,
                case.getValue("expect").jsonPrimitive.contentOrNull,
                found,
            )
        }
    }

    @Test
    fun `the card shows under the recorded answer and no other`() {
        assertTrue(FirstAnswer.shows("a1", answer(id = "a1")))
        assertFalse(FirstAnswer.shows("a1", answer(id = "a2")))
        assertFalse(FirstAnswer.shows(null, answer(id = "a1")))
    }
}
