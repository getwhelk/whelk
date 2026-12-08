package app.whelk.core.storage

import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.event.MessageStart
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Before
import org.junit.Test

class KeystoreRecordTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Before
    fun setUp() = WhelkRecord.discard(context)

    @After
    fun tearDown() = WhelkRecord.discard(context)

    @Test
    fun aRecordKeyedByTheKeystoreOpensAgainAndStaysEncrypted() =
        runBlocking {
            WhelkRecord.open(context).use { record ->
                val store = ConversationStore(record, ContextRecordStrings(context))
                store.create(Conversation(id = "c1", title = "Kept"))
                store.append("c1", listOf(SessionEvent.Start(MessageStart(messageId = "m1", role = Role.USER))))
            }

            WhelkRecord.open(context).use { record ->
                val store = ConversationStore(record, ContextRecordStrings(context))
                assertEquals(listOf("Kept"), store.conversations().first().map { it.title })
                assertEquals(1, store.rawEvents("c1").size)
            }

            val header =
                WhelkRecord
                    .file(context)
                    .inputStream()
                    .use { it.readNBytes(16) }
                    .decodeToString()
            assertNotEquals("SQLite format 3\u0000", header)
        }
}
