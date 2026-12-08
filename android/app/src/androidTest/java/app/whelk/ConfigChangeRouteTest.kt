package app.whelk

import android.content.Intent
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.adapter.Dialect
import app.whelk.core.adapter.ModelInfo
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.push.WakeNotification
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import java.util.UUID

class ConfigChangeRouteTest {
    @get:Rule val compose = createEmptyComposeRule()

    private val application = ApplicationProvider.getApplicationContext<WhelkApplication>()
    private val container get() = application.container

    @After
    fun tearDown() {
        shell("wm size reset")
        shell("wm density reset")
    }

    @Test
    fun twoQuickConfigurationChangesKeepTheOpenConversation() {
        val conversationId = UUID.randomUUID().toString()
        runBlocking { seed(conversationId) }
        compact()

        val open =
            Intent(application, WhelkActivity::class.java)
                .putExtra(WakeNotification.EXTRA_OPEN_CONVERSATION, conversationId)
        ActivityScenario.launch<WhelkActivity>(open).use {
            compose.waitUntil(15_000) { composerShown() }

            // Two quick configuration changes recreate the activity twice. The
            // saved start route must reopen the conversation, not the root list.
            expanded()
            compact()

            compose.waitUntil(10_000) { composerShown() }
            assertTrue(
                "the open conversation was lost across two configuration changes",
                composerShown(),
            )
        }
    }

    private fun composerShown(): Boolean = compose.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isNotEmpty()

    private suspend fun seed(conversationId: String) {
        container.settings.setCompletedSetupFlow(true)
        container.settings.setBlockScreenCapture(false)
        val row =
            ServerConfig(
                name = "Config test",
                baseUrl = "http://127.0.0.1:1",
                kind = ServerKind.OPENAI_COMPAT,
                dialect = Dialect.GENERIC,
                defaultModel = MODEL,
                cachedModels = listOf(ModelInfo(id = MODEL)),
            )
        container.servers.save(row)
        container.conversations.create(
            Conversation(id = conversationId, title = "Config test", serverId = row.id, modelId = MODEL),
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
        const val MODEL = "config-model"
    }
}
