package app.whelk

import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.event.PermissionOption
import app.whelk.core.storage.ContextRecordStrings
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ConversationStore
import app.whelk.core.storage.WhelkRecord
import app.whelk.ui.WaitingForYouScreen
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import uniffi.whelk_core.WaitingItem

class WaitingForYouTest {
    @get:Rule val compose = createComposeRule()

    private lateinit var record: WhelkRecord
    private lateinit var store: ConversationStore

    @Before
    fun setUp() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        record = WhelkRecord.inMemory()
        store = ConversationStore(record, ContextRecordStrings(context))
    }

    @After
    fun tearDown() = record.close()

    private suspend fun remote(
        seq: Long,
        payload: String,
    ) {
        val type = Regex("\"type\":\"([a-z_]+)\"").find(payload)!!.groupValues[1]
        store.applyRemoteEvent("c1", "other-device", seq, 1_700_000_000_000 + seq, type, payload, "")
    }

    private suspend fun parked() {
        store.create(Conversation(id = "c1", title = "Fix the build", agentSessionId = "s1"))
        remote(1, """{"type":"message_start","message_id":"m1","role":"assistant"}""")
        remote(2, """{"type":"tool_call_start","tool_call_id":"t1","message_id":"m1","name":"forge.push"}""")
        remote(
            3,
            """{"type":"permission_request","request_id":"p1","tool_call_id":"t1","title":"Allow forge.push?",""" +
                """"options":[{"id":"once","label":"Allow once","kind":"allow"},""" +
                """{"id":"deny","label":"Deny","kind":"deny"}],"kind":"forge.push"}""",
        )
    }

    @Test
    fun aParkedApprovalIsAnsweredInPlaceAndLeavesWhenAnsweredElsewhere() =
        runBlocking {
            parked()
            val list = store.waiting().first()
            assertEquals(listOf("Fix the build"), list.items.map { it.sessionTitle })

            var answered: Pair<WaitingItem, PermissionOption>? = null
            compose.setContent {
                WhelkTheme {
                    WaitingForYouScreen(
                        list = list,
                        answering = emptySet(),
                        failures = emptyMap(),
                        onAnswer = { item, option -> answered = item to option },
                        onOpen = {},
                        onBack = {},
                    )
                }
            }
            compose.onNodeWithText("Fix the build").assertExists()
            compose.onNodeWithText("Allow forge.push?").assertExists()
            compose.onNodeWithText("PUSH").assertExists()
            compose.onNodeWithText("Allow once").performClick()
            compose.waitForIdle()
            assertEquals("p1", answered?.first?.requestId)
            assertEquals("once", answered?.second?.id)

            remote(4, """{"type":"permission_resolved","request_id":"p1","resolution":"answered_elsewhere"}""")
            assertTrue(
                store
                    .waiting()
                    .first()
                    .items
                    .isEmpty(),
            )
        }
}
