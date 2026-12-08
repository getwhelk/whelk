package app.whelk

import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.whelk.core.event.Role
import app.whelk.core.event.Segment
import app.whelk.core.event.StopReason
import app.whelk.core.event.TranscriptMessage
import app.whelk.ui.chat.MessageView
import app.whelk.ui.theme.WhelkTheme
import org.junit.Rule
import org.junit.Test

class ReasoningBlockTest {
    @get:Rule val compose = createComposeRule()

    private val thought = "Weighing two ways to answer."

    private fun message(streaming: Boolean) =
        TranscriptMessage(
            id = "m1",
            role = Role.ASSISTANT,
            model = "qwen3-30b",
            segments = listOf(Segment.Reasoning(thought)),
            stopReason = if (streaming) null else StopReason.NATURAL,
        )

    private fun show(streaming: Boolean) {
        compose.setContent {
            WhelkTheme { MessageView(message(streaming = streaming)) }
        }
    }

    @Test
    fun thinkingIsOpenWhileTheModelIsStillWorking() {
        show(streaming = true)
        compose.onNodeWithText("THINKING").assertExists()
        compose.onNodeWithText(thought).assertExists()
    }

    @Test
    fun reasoningIsClosedOnceTheAnswerHasArrived() {
        show(streaming = false)
        compose.onNodeWithText("REASONING").assertExists()
        compose.onNodeWithText(thought).assertDoesNotExist()
    }

    @Test
    fun aTapOpensAFinishedBlock() {
        show(streaming = false)
        compose.onNodeWithText("REASONING").performClick()
        compose.onNodeWithText(thought).assertExists()
    }

    @Test
    fun aTapClosesALiveBlock() {
        show(streaming = true)
        compose.onNodeWithText("THINKING").performClick()
        compose.onNodeWithText(thought).assertDoesNotExist()
    }
}
