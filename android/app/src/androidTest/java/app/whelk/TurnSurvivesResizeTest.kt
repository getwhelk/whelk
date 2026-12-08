package app.whelk

import android.content.Intent
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.adapter.Dialect
import app.whelk.core.adapter.ModelInfo
import app.whelk.core.event.StopReason
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.push.WakeNotification
import app.whelk.ui.TAG_DETAIL_PANE
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import java.util.UUID
import java.util.concurrent.TimeUnit

class TurnSurvivesResizeTest {
    @get:Rule val compose = createEmptyComposeRule()

    private val application = ApplicationProvider.getApplicationContext<WhelkApplication>()
    private val container get() = application.container
    private val server = FakeChatServer(MODEL)

    @After
    fun tearDown() {
        server.close()
        shell("wm size reset")
        shell("wm density reset")
    }

    @Test
    fun aTurnFinishesThroughAResizeInEachDirection() {
        val conversationId = UUID.randomUUID().toString()
        runBlocking { seed(conversationId) }
        compact()

        val open =
            Intent(application, WhelkActivity::class.java)
                .putExtra(WakeNotification.EXTRA_OPEN_CONVERSATION, conversationId)
        ActivityScenario.launch<WhelkActivity>(open).use {
            compose.waitUntil(15_000) {
                compose.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isNotEmpty()
            }
            compose.onAllNodes(hasSetTextAction()).onFirst().performTextInput("Count the words.")
            compose.onNodeWithContentDescription(application.getString(R.string.a11y_send)).performClick()

            assertTrue("the server never started the answer", server.started.tryAcquire(15, TimeUnit.SECONDS))
            expanded()
            compose.waitUntil(10_000) { compose.onAllNodesWithTag(TAG_DETAIL_PANE).fetchSemanticsNodes().isNotEmpty() }
            compact()
            assertTrue("the server never finished the answer", server.finished.tryAcquire(30, TimeUnit.SECONDS))

            val reply = waitForReply(compose, container, conversationId)
            assertEquals("the record must hold the full reply", server.reply, reply.first)
            assertEquals(StopReason.NATURAL, reply.second)
        }
    }

    private suspend fun seed(conversationId: String) {
        container.settings.setCompletedSetupFlow(true)
        container.settings.setBlockScreenCapture(false)
        val row =
            ServerConfig(
                name = "Resize test",
                baseUrl = server.baseUrl,
                kind = ServerKind.OPENAI_COMPAT,
                dialect = Dialect.GENERIC,
                defaultModel = MODEL,
                cachedModels = listOf(ModelInfo(id = MODEL)),
            )
        container.servers.save(row)
        container.conversations.create(
            Conversation(id = conversationId, title = "Resize test", serverId = row.id, modelId = MODEL),
        )
    }

    private fun compact() {
        shell("wm size 1080x2400")
        shell("wm density 420")
    }

    private fun expanded() {
        shell("wm size 2560x1600")
        shell("wm density 320")
    }

    private fun shell(command: String) {
        InstrumentationRegistry
            .getInstrumentation()
            .uiAutomation
            .executeShellCommand(command)
            .close()
        Thread.sleep(500)
        compose.waitForIdle()
    }

    private companion object {
        const val MODEL = "resize-model"
    }
}
