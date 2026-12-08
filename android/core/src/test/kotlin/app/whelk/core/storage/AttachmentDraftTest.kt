package app.whelk.core.storage

import app.whelk.core.adapter.MessageAttachment
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class AttachmentDraftTest {
    private lateinit var record: WhelkRecord
    private lateinit var attachments: AttachmentStore
    private lateinit var conversations: ConversationStore

    @Before
    fun setUp() {
        record = WhelkRecord.inMemory(testSeed)
        attachments = AttachmentStore(record)
        conversations = ConversationStore(record, TestStrings)
    }

    @After
    fun tearDown() = record.close()

    private val file =
        MessageAttachment(
            kind = MessageAttachment.Kind.TEXT,
            mimeType = "text/plain",
            filename = "shared.txt",
            base64 = "aGVsbG8=",
        )

    @Test
    fun aDraftsFilesAreDroppedOnceTheTurnIsSent() =
        runTest {
            conversations.create(Conversation(id = "c1", title = "t"))
            attachments.save("c1", DRAFT_MESSAGE_ID, listOf(file))
            assertEquals(1, attachments.forMessage("c1", DRAFT_MESSAGE_ID).size)

            attachments.save("c1", "m1", listOf(file))
            attachments.deleteForMessage("c1", DRAFT_MESSAGE_ID)

            assertTrue(attachments.forMessage("c1", DRAFT_MESSAGE_ID).isEmpty())
            assertEquals(
                "the sent turn keeps its files",
                1,
                attachments.forMessage("c1", "m1").size,
            )
        }

    @Test
    fun everyMessagesFilesComeBackGroupedByMessage() =
        runTest {
            conversations.create(Conversation(id = "c1", title = "t"))
            attachments.save("c1", "m1", listOf(file))
            attachments.save("c1", "m2", listOf(file, file))

            val grouped = attachments.forConversation("c1")

            assertEquals(setOf("m1", "m2"), grouped.keys)
            assertEquals(1, grouped["m1"]?.size)
            assertEquals(2, grouped["m2"]?.size)
        }

    @Test
    fun theTranscriptIndexHasNoBytesAndNoDraft() =
        runTest {
            conversations.create(Conversation(id = "c1", title = "t"))
            attachments.save("c1", DRAFT_MESSAGE_ID, listOf(file))
            attachments.save("c1", "m1", listOf(file))

            val index = attachments.forConversation("c1")

            assertEquals("the draft is not part of any turn", setOf("m1"), index.keys)
            assertEquals(
                "the index carries no bytes",
                "",
                index
                    .getValue("m1")
                    .single()
                    .base64,
            )
            val id = index.getValue("m1").single().id
            assertEquals("hello", attachments.bytes(id)?.decodeToString())
        }

    @Test
    fun everyTurnsFilesAreReReadForHistory() =
        runTest {
            conversations.create(Conversation(id = "c1", title = "t"))
            val image =
                MessageAttachment(
                    kind = MessageAttachment.Kind.IMAGE,
                    mimeType = "image/png",
                    filename = "shot.png",
                    base64 = "AAAA",
                )
            attachments.save("c1", "m1", listOf(file, image))

            val history = attachments.forHistory("c1")

            assertEquals("both the document and the image come back", 2, history.getValue("m1").size)
            assertEquals(
                "an image is re-sent as a part, so it must carry its bytes",
                1,
                history.getValue("m1").count { it.kind.isImagePart && it.base64.isNotEmpty() },
            )
            assertEquals(
                "a document is re-read with its bytes, or its text cannot be inlined",
                "hello",
                java.util.Base64
                    .getDecoder()
                    .decode(history.getValue("m1").single { !it.kind.isImagePart }.base64)
                    .decodeToString(),
            )
        }

    @Test
    fun anUnknownKindIsNotTreatedAsText() =
        runTest {
            conversations.create(Conversation(id = "c1", title = "t"))
            record.store.addAttachments(
                listOf(
                    uniffi.whelk_record.AttachmentRow(
                        id = "a1",
                        conversationId = "c1",
                        messageId = "m1",
                        kind = "hologram",
                        mimeType = "text/plain",
                        filename = "shared.txt",
                        data = "hello".toByteArray(),
                        createdAt = 1,
                    ),
                ),
            )

            val read = attachments.forMessage("c1", "m1").single()

            assertTrue("an unknown kind must not decode as text", read.kind != MessageAttachment.Kind.TEXT)
            assertTrue("and must not be sent as an image part", !read.kind.isImagePart)
        }

    @Test
    fun theDeleteIsScopedToOneConversation() =
        runTest {
            conversations.create(Conversation(id = "c1", title = "t"))
            conversations.create(Conversation(id = "c2", title = "t"))
            attachments.save("c1", DRAFT_MESSAGE_ID, listOf(file))
            attachments.save("c2", DRAFT_MESSAGE_ID, listOf(file))

            attachments.deleteForMessage("c1", DRAFT_MESSAGE_ID)

            assertTrue(attachments.forMessage("c1", DRAFT_MESSAGE_ID).isEmpty())
            assertEquals(1, attachments.forMessage("c2", DRAFT_MESSAGE_ID).size)
        }
}
