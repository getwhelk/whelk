package app.whelk

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.dp
import app.whelk.ui.chat.FoldContinuity
import org.junit.Rule
import org.junit.Test
import uniffi.whelk_core.transcriptRestsAtEnd
import uniffi.whelk_core.transcriptScrollsToEnd

class TranscriptSendScrollTest {
    @get:Rule val compose = createComposeRule()

    private val size = mutableStateOf(200)
    private val sentFrom = mutableStateOf<Int?>(null)

    private fun showLongTranscript() {
        compose.setContent {
            val state: LazyListState = rememberLazyListState()
            val density = LocalDensity.current.density
            Box(Modifier.height(300.dp)) {
                LazyColumn(Modifier.fillMaxSize(), state = state) {
                    items((0 until size.value).toList()) { index ->
                        Text("message $index", Modifier.height(40.dp).testTag("msg-$index"))
                    }
                }
            }
            LaunchedEffect(size.value) {
                val last = state.layoutInfo.totalItemsCount - 1
                if (last < 0) return@LaunchedEffect
                val info = state.layoutInfo
                val tail = info.visibleItemsInfo.lastOrNull()
                val distance =
                    if (tail?.index == last) {
                        (tail.offset + tail.size - info.viewportEndOffset)
                            .coerceAtLeast(0)
                            .toDouble() / density
                    } else {
                        Double.MAX_VALUE
                    }
                val follows = FoldContinuity.followsOwnSend(sentFrom.value, size.value)
                if (transcriptScrollsToEnd(follows, transcriptRestsAtEnd(distance))) {
                    state.animateScrollToItem(last)
                }
                if (follows) sentFrom.value = null
            }
        }
    }

    @Test
    fun aSentMessageScrollsTheTranscriptToIt() {
        showLongTranscript()
        // A long transcript opens at the top, so the tail is off screen.
        compose.onNodeWithTag("msg-199").assertDoesNotExist()

        // A send appends a message; the transcript must follow it into view.
        sentFrom.value = size.value
        size.value = size.value + 1
        compose.waitForIdle()

        compose.onNodeWithTag("msg-200").assertIsDisplayed()
    }

    @Test
    fun anIncomingMessageWhileScrolledUpDoesNotDragTheView() {
        showLongTranscript()
        // No send: an incoming message must not pull a reader away from history.
        size.value = size.value + 1
        compose.waitForIdle()

        compose.onNodeWithTag("msg-200").assertDoesNotExist()
    }
}
