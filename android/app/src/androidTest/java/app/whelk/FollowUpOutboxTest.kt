package app.whelk

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.event.ContextSnapshot
import app.whelk.core.event.MessageStart
import app.whelk.core.event.PromptDequeued
import app.whelk.core.event.PromptQueued
import app.whelk.core.event.QueueOutcome
import app.whelk.core.event.QueueReason
import app.whelk.core.event.QueuedPromptState
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import app.whelk.core.storage.ContextRecordStrings
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ConversationStore
import app.whelk.core.storage.WhelkRecord
import app.whelk.ui.chat.FollowUpBubble
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test

class FollowUpOutboxTest {
    @get:Rule val compose = createComposeRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private lateinit var record: WhelkRecord
    private lateinit var store: ConversationStore

    @Before
    fun setUp() {
        record = WhelkRecord.inMemory()
        store = ConversationStore(record, ContextRecordStrings(context))
    }

    @After
    fun tearDown() = record.close()

    private suspend fun queue(id: String) =
        store.append("c1", listOf(SessionEvent.Queued(PromptQueued(id, "say $id", QueueReason.FOLLOW_UP))))

    private suspend fun dequeue(
        id: String,
        outcome: QueueOutcome,
    ) = store.append("c1", store.withFollowUps("c1", listOf(SessionEvent.Dequeued(PromptDequeued(id, outcome)))))

    @Test
    fun aFollowUpShowsAtOnceDeliversInOrderRetriesAndSurvivesARestart() =
        runBlocking {
            store.create(Conversation(id = "c1", title = "Streaming"))
            store.append("c1", listOf(SessionEvent.Start(MessageStart(messageId = "a1", role = Role.ASSISTANT))))
            queue("q1")
            queue("q2")

            val queued = store.liveTranscript("c1").now().queuedPrompts
            assertEquals(listOf("say q1", "say q2"), queued.map { it.text })
            var retried: String? = null
            var shown by mutableStateOf(queued)
            compose.setContent {
                WhelkTheme {
                    Column {
                        shown.forEach { prompt ->
                            FollowUpBubble(prompt, sending = false, files = emptyList(), {
                                retried =
                                    prompt.id
                            }, {})
                        }
                    }
                }
            }
            compose.onNodeWithText("say q1").assertExists()

            val mention = ContextSnapshot(messageId = "q1", mention = "docs/", text = "notes", files = emptyList())
            store.append("c1", listOf(SessionEvent.Mention(mention)))
            dequeue("q1", QueueOutcome.SENT)
            dequeue("q2", QueueOutcome.FAILED)
            val reopened = ConversationStore(record, ContextRecordStrings(context)).liveTranscript("c1").now()
            assertEquals(listOf("", "say q1"), reopened.messages.map { it.text })
            assertEquals(Role.USER, reopened.messages.last().role)
            assertEquals(
                listOf("docs/"),
                reopened.messages
                    .last()
                    .mentions
                    .map { it.mention },
            )
            val failed = reopened.queuedPrompts.single()
            assertEquals(QueuedPromptState.FAILED, failed.state)

            shown = listOf(failed)
            compose.waitForIdle()
            compose.onNodeWithText(context.getString(R.string.follow_up_failed)).assertExists()
            compose.onNodeWithText(context.getString(R.string.turn_retry)).performClick()
            compose.waitForIdle()
            assertEquals("q2", retried)
        }

    @Test
    fun aFollowUpIsDeliveredWhileAnotherConversationIsOpen() =
        runBlocking {
            val container = context.whelk
            val away = "follow-up-away-${System.nanoTime()}"
            container.conversations.create(Conversation(id = away, title = "A"))
            container.conversations.create(Conversation(id = "$away-open", title = "B"))
            val queued = PromptQueued("$away-q", "while you are away", QueueReason.FOLLOW_UP)
            container.conversations.append(away, listOf(SessionEvent.Queued(queued)))

            container.drainer.drain(away)
            val delivered =
                withTimeoutOrNull(15_000) {
                    while (container.conversations.rawEvents(away).none { it.typeTag == "message_start" }) delay(100)
                    true
                }
            assertEquals("the queued message became the user turn of A", true, delivered)
        }
}
