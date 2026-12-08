package app.whelk

import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.SessionError
import app.whelk.ui.chat.displayMessage
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Test

class UpstreamRetryingParityTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val json = Json { ignoreUnknownKeys = true }

    @Test
    fun theUpstreamRetryingSampleRendersTheSharedSentence() {
        val line =
            context.assets.open("samples.jsonl").bufferedReader().useLines { lines ->
                lines.first { it.contains("\"message_key\":\"upstream_retrying\"") }
            }
        val error = json.decodeFromString(SessionError.serializer(), line)
        assertEquals(ErrorReason.UPSTREAM_RETRYING, error.messageKey)

        val rendered = error.displayMessage(context.resources)
        assertEquals(
            "The model server did not answer. Trying again in 2 s (attempt 3 of 4).",
            rendered,
        )
    }
}
