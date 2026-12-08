package app.whelk

import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ConversationStore
import app.whelk.core.storage.RecordStrings
import app.whelk.core.storage.WhelkRecord
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Before
import org.junit.Test
import uniffi.whelk_core.SpeakerLabels

class LongConversationSeedTest {
    private lateinit var record: WhelkRecord
    private lateinit var store: ConversationStore

    @Before
    fun setUp() {
        record = WhelkRecord.inMemory(ByteArray(32) { 7 })
        store = ConversationStore(record, Strings)
    }

    @After
    fun tearDown() = record.close()

    @Test
    fun theSeedWritesATwoThousandMessageConversationThatFolds() =
        runBlocking {
            store.create(
                Conversation(id = LongConversationSeed.CONVERSATION_ID, title = LongConversationSeed.TITLE),
            )
            store.importEvents(
                LongConversationSeed.CONVERSATION_ID,
                LongConversationSeed.events(2000).map { 0L to it },
            )

            val state = store.liveTranscript(LongConversationSeed.CONVERSATION_ID).readable()
            assertEquals("the seed must write 2,000 messages", 2000, state.messages.size)
            assertFalse("the seeded log must fold to a resting transcript", state.isStreaming)
        }

    private object Strings : RecordStrings {
        override val untitledArtifact = "Untitled artifact"
        override val speakers =
            SpeakerLabels(user = "You", assistant = "Assistant", system = "System", toolResult = "Result")
        override val logUnreadable = "This conversation can't be read."
    }
}
