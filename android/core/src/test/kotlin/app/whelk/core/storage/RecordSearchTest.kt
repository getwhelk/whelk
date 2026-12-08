package app.whelk.core.storage

import app.whelk.core.event.Channel
import app.whelk.core.event.MessageDelta
import app.whelk.core.event.MessageEnd
import app.whelk.core.event.MessageStart
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.StopReason
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.whelk_core.searchMinQueryChars

class RecordSearchTest {
    private lateinit var record: WhelkRecord
    private lateinit var store: ConversationStore

    @Before
    fun setUp() {
        record = WhelkRecord.inMemory(testSeed)
        store = ConversationStore(record, TestStrings)
    }

    @After
    fun tearDown() = record.close()

    private fun turn(
        id: String,
        role: Role,
        text: String,
        channel: Channel = Channel.TEXT,
    ): List<SessionEvent> =
        listOf(
            SessionEvent.Start(MessageStart(messageId = id, role = role)),
            SessionEvent.Delta(
                MessageDelta(messageId = id, channel = channel, text = text),
            ),
            SessionEvent.End(
                MessageEnd(messageId = id, stopReason = StopReason.NATURAL),
            ),
        )

    private suspend fun conversation(
        id: String,
        title: String,
        events: List<SessionEvent>,
    ) {
        store.create(Conversation(id = id, title = title, createdAt = 1, updatedAt = 1))
        store.append(id, events)
    }

    @Test
    fun aWordInsideAMessageIsFoundWithTheConversationItIsIn() =
        runTest {
            conversation(
                "c1",
                "Molluscs",
                turn("a1", Role.ASSISTANT, "a whelk is a predatory sea snail"),
            )

            val results = store.search("snail")

            assertEquals(1, results.hits.size)
            assertEquals("c1", results.hits[0].conversationId)
            assertEquals("Molluscs", results.hits[0].conversationTitle)
            assertEquals("assistant", results.hits[0].role)
            assertTrue(results.hits[0].snippet.contains("snail"))
            assertEquals(false, results.truncated)
        }

    @Test
    fun whatTheModelSaidIsFoundNotOnlyWhatThePersonTyped() =
        runTest {
            conversation(
                "c1",
                "Molluscs",
                turn("u1", Role.USER, "where does a whelk live") +
                    turn("a1", Role.ASSISTANT, "a whelk lives on the sea floor"),
            )

            assertEquals(listOf("user", "assistant"), store.search("whelk").hits.map { it.role })
        }

    @Test
    fun aTitleThatMatchesIsNotAMessageThatMatches() =
        runTest {
            conversation("c1", "Whelks", turn("a1", Role.ASSISTANT, "nothing relevant here"))

            assertTrue(store.search("whelk").hits.isEmpty())
        }

    @Test
    fun aQueryUnderTheFloorMatchesNothingEvenWhenItIsThere() =
        runTest {
            conversation("c1", "Molluscs", turn("a1", Role.ASSISTANT, "in the sea"))

            assertTrue(store.search("in").hits.isEmpty())
            assertEquals(3, searchMinQueryChars().toInt())
        }

    @Test
    fun anEmptyRecordAnswersWithNothingRatherThanFailing() =
        runTest {
            assertTrue(store.search("whelk").hits.isEmpty())
        }

    @Test
    fun reasoningIsNotSearchedBecauseItIsNotOnTheScreen() =
        runTest {
            conversation(
                "c1",
                "Molluscs",
                listOf(
                    SessionEvent.Start(
                        MessageStart(messageId = "a1", role = Role.ASSISTANT),
                    ),
                    SessionEvent.Delta(
                        MessageDelta(
                            messageId = "a1",
                            channel = Channel.REASONING,
                            text = "gastropod",
                        ),
                    ),
                    SessionEvent.Delta(
                        MessageDelta(
                            messageId = "a1",
                            channel = Channel.TEXT,
                            text = "it is a sea snail",
                        ),
                    ),
                    SessionEvent.End(
                        MessageEnd(messageId = "a1", stopReason = StopReason.NATURAL),
                    ),
                ),
            )

            assertTrue(store.search("gastropod").hits.isEmpty())
            assertEquals(1, store.search("snail").hits.size)
        }

    @Test
    fun caseFoldsTheCoresWayRatherThanKotlins() =
        runTest {
            conversation("c1", "Places", turn("a1", Role.ASSISTANT, "İstanbul"))

            assertTrue(store.search("istanbul").hits.isEmpty())
        }
}
