package app.whelk.core.storage

import app.whelk.core.event.MessageEnd
import app.whelk.core.event.MessageStart
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.StopReason
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.whelk_core.SealState
import uniffi.whelk_core.SignatureState
import java.io.File

class RecordAdoptionTest {
    private val fixtures = File("../../whelk-record/tests/fixtures")
    private val manifest: JsonObject =
        Json.parseToJsonElement(File(fixtures, "android-sqlcipher-v14.sqlite.json").readText()).jsonObject
    private lateinit var path: String

    @Before
    fun setUp() {
        path = scratchRecordPath()
        File(fixtures, "android-sqlcipher-v14.sqlite").copyTo(File(path))
    }

    @After
    fun tearDown() {
        for (suffix in listOf("", "-wal", "-shm", "-journal")) File(path + suffix).delete()
    }

    private fun bytes(field: String): ByteArray =
        manifest
            .getValue(field)
            .jsonPrimitive.content
            .chunked(2)
            .map { it.toInt(16).toByte() }
            .toByteArray()

    private fun open(): WhelkRecord = WhelkRecord.open(path, bytes("key_bytes_hex"), bytes("device_seed_hex"))

    private val conversations get() = manifest.getValue("conversations").jsonArray.map { it.jsonObject }

    private fun table(name: String): Int =
        manifest
            .getValue("tables")
            .jsonObject
            .getValue(name)
            .jsonPrimitive.int

    @Test
    fun theConversationsTheirEventsAndTheirSealsReadBackThroughTheFacade() =
        runTest {
            open().use { record ->
                val store = ConversationStore(record, TestStrings)

                assertEquals(
                    conversations.map { it.getValue("id").jsonPrimitive.content },
                    store.conversations().first().map { it.id },
                )
                for (expected in conversations) {
                    val id = expected.getValue("id").jsonPrimitive.content
                    val conversation = requireNotNull(store.conversation(id))
                    assertEquals(expected.getValue("title").jsonPrimitive.content, conversation.title)
                    assertEquals(expected.getValue("created_at_ms").jsonPrimitive.long, conversation.createdAt)
                    assertEquals(expected.getValue("updated_at_ms").jsonPrimitive.long, conversation.updatedAt)

                    val events = expected.getValue("events").jsonArray.map { it.jsonObject }
                    val rows = store.rawEvents(id)
                    assertEquals(events.map { it.getValue("seq").jsonPrimitive.long }, rows.map { it.seq })
                    assertEquals(events.map { it.getValue("device").jsonPrimitive.content }, rows.map { it.device })
                    assertEquals(events.map { it.getValue("type").jsonPrimitive.content }, rows.map { it.typeTag })
                    assertEquals(
                        events.map { it.getValue("timestamp_ms").jsonPrimitive.long },
                        rows.map { it.timestampMillis },
                    )
                    assertEquals(
                        events.map { it.getValue("type").jsonPrimitive.content },
                        store.events(id).map { it.event.typeTag },
                    )

                    val seal = expected.getValue("seal").jsonObject
                    assertEquals("intact", seal.getValue("state").jsonPrimitive.content)
                    assertEquals("signed", seal.getValue("signature").jsonPrimitive.content)
                    val report = store.sealReport(id)
                    assertEquals(SealState.Intact, report.state)
                    assertEquals(SignatureState.SIGNED, report.signature)
                }

                assertEquals(table("server"), record.store.servers().size)
                assertEquals(table("preset"), PresetStore(record).presets().size)
                val projects = ProjectStore(record)
                val project = projects.projects().single()
                assertEquals(table("project"), projects.projects().size)
                assertEquals(table("projectFile"), projects.files(project.id).size)
                assertEquals(table("mentionGrant"), MentionGrantStore(record).grants().size)
                assertEquals(
                    table("attachment"),
                    AttachmentStore(record).forHistory("conv-files").values.sumOf { it.size },
                )
            }
        }

    @Test
    fun anAdoptedConversationTakesNewEventsAndKeepsItsSeal() =
        runTest {
            val sealed = conversations.first { it.getValue("title").jsonPrimitive.content == "Sealed" }
            val id = sealed.getValue("id").jsonPrimitive.content
            val held = sealed.getValue("events").jsonArray.size
            open().use { record ->
                ConversationStore(record, TestStrings).append(
                    id,
                    listOf(
                        SessionEvent.Start(MessageStart(messageId = "after-adoption", role = Role.USER)),
                        SessionEvent.End(MessageEnd("after-adoption", StopReason.NATURAL)),
                        SessionEvent.Done,
                    ),
                )
            }

            open().use { record ->
                val reopened = ConversationStore(record, TestStrings)
                val rows = reopened.rawEvents(id)
                assertEquals(held + 3, rows.size)
                assertEquals(listOf(7L, 8L, 9L), rows.takeLast(3).map { it.seq })
                val report = reopened.sealReport(id)
                assertEquals(SealState.Intact, report.state)
                assertEquals(SignatureState.SIGNED, report.signature)
            }
        }

    @Test
    fun theAdoptedFileStaysEncrypted() {
        open().close()
        val header = File(path).inputStream().use { it.readNBytes(16) }.decodeToString()
        assertTrue("the adopted record must not be plaintext", header != "SQLite format 3\u0000")
    }
}
