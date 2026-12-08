package app.whelk

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.adapter.Dialect
import app.whelk.core.adapter.ModelInfo
import app.whelk.core.event.StopReason
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import app.whelk.ui.TAG_LIST_PANE
import app.whelk.ui.TAG_PANE_DIVIDER
import app.whelk.ui.TAG_SEND_ACCENT
import app.whelk.ui.TAG_SEND_QUIET
import app.whelk.ui.paneCloseTag
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import uniffi.whelk_core.PaneSide
import java.util.UUID
import java.util.concurrent.TimeUnit

class TwoSessionsTest {
    @get:Rule val compose = createEmptyComposeRule()

    private val application = ApplicationProvider.getApplicationContext<WhelkApplication>()
    private val container get() = application.container
    private val server = FakeChatServer(MODEL)
    private val plan = UUID.randomUUID().toString()
    private val build = UUID.randomUUID().toString()

    @After
    fun tearDown() {
        server.close()
        shell("wm size reset")
        shell("wm density reset")
    }

    @Test
    fun twoSessionsOpenSideBySideResizeAndCloseWithoutCancellingATurn() {
        runBlocking { seed() }
        shell("wm size 2560x1600")
        shell("wm density 320")
        ActivityScenario.launch(WhelkActivity::class.java).use {
            row("Plan the week").performClick()
            send(composerAt(0), "Plan the meeting.")
            assertTrue("the first answer never started", server.started.tryAcquire(15, TimeUnit.SECONDS))
            assertTrue("the first answer never finished", server.finished.tryAcquire(30, TimeUnit.SECONDS))

            row("Fix the build").performTouchInput { longClick() }
            compose.onNodeWithText(application.getString(R.string.conversation_open_beside)).performClick()
            compose.waitUntil(10_000) { exists(paneCloseTag(PaneSide.BESIDE)) }
            assertTrue(exists(paneCloseTag(PaneSide.PRIMARY)))
            assertEquals(2, compose.onAllNodes(composer).fetchSemanticsNodes().size)
            assertEquals(1, compose.onAllNodesWithTag(TAG_SEND_ACCENT).fetchSemanticsNodes().size)
            assertEquals(1, compose.onAllNodesWithTag(TAG_SEND_QUIET).fetchSemanticsNodes().size)
            composerAt(1).performClick()
            compose.waitUntil(5_000) {
                val accent = compose.onAllNodesWithTag(TAG_SEND_ACCENT).fetchSemanticsNodes()
                val quiet = compose.onAllNodesWithTag(TAG_SEND_QUIET).fetchSemanticsNodes()
                accent.size == 1 && quiet.size == 1 && accent[0].positionOnScreen.x > quiet[0].positionOnScreen.x
            }

            val divider = compose.onNodeWithTag(TAG_PANE_DIVIDER)
            divider.performSemanticsAction(SemanticsActions.SetProgress) { it(0.55f) }
            assertEquals("55%", divider.fetchSemanticsNode().config.getOrNull(SemanticsProperties.StateDescription))
            divider.performSemanticsAction(SemanticsActions.SetProgress) { it(0.01f) }
            val clamped = divider.fetchSemanticsNode().config[SemanticsProperties.ProgressBarRangeInfo].current
            assertTrue("a pane keeps its minimum width, got $clamped", clamped > 0.1f)

            send(composerAt(1), "Count the words.")
            assertTrue("the second answer never started", server.started.tryAcquire(15, TimeUnit.SECONDS))
            compose.onNodeWithTag(paneCloseTag(PaneSide.BESIDE)).performClick()
            compose.waitUntil(5_000) { !exists(TAG_PANE_DIVIDER) }
            assertTrue("the closed pane's answer stopped", server.finished.tryAcquire(30, TimeUnit.SECONDS))
            val reply = waitForReply(compose, container, build)
            assertEquals("closing a pane never cancels its turn", server.reply, reply.first)
            assertEquals(StopReason.NATURAL, reply.second)

            row("Fix the build").performTouchInput { longClick() }
            compose.onNodeWithText(application.getString(R.string.conversation_open_beside)).performClick()
            compose.waitUntil(10_000) { exists(paneCloseTag(PaneSide.PRIMARY)) }
            compose.onNodeWithTag(paneCloseTag(PaneSide.PRIMARY)).performClick()
            compose.waitUntil(5_000) { !exists(TAG_PANE_DIVIDER) }
            compose.onAllNodesWithText(server.reply.trim(), substring = true).onFirst().assertExists()
        }
    }

    private fun row(title: String): SemanticsNodeInteraction {
        val matcher = SemanticsMatcher.keyIsDefined(SemanticsProperties.Selected) and hasText(title)
        compose.waitUntil(15_000) { compose.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty() }
        return compose.onNode(matcher)
    }

    private fun exists(tag: String) = compose.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()

    private val composer = hasSetTextAction() and !hasAnyAncestor(hasTestTag(TAG_LIST_PANE))

    private fun composerAt(index: Int): SemanticsNodeInteraction {
        compose.waitUntil(15_000) { compose.onAllNodes(composer).fetchSemanticsNodes().size > index }
        val left =
            compose
                .onAllNodes(composer)
                .fetchSemanticsNodes()
                .map { it.positionOnScreen.x }
                .sorted()[index]
        return compose.onNode(composer and SemanticsMatcher("at $left") { it.positionOnScreen.x == left })
    }

    private fun send(
        composer: SemanticsNodeInteraction,
        text: String,
    ) {
        composer.performTextInput(text)
        val send = application.getString(R.string.a11y_send)
        val x = composer.fetchSemanticsNode().positionOnScreen.x
        val button =
            compose
                .onAllNodes(hasContentDescription(send))
                .fetchSemanticsNodes()
                .filter { it.positionOnScreen.x > x }
                .minBy { it.positionOnScreen.x }
        compose.onNode(SemanticsMatcher("the send button of this pane") { it.id == button.id }).performClick()
    }

    private suspend fun seed() {
        container.settings.setCompletedSetupFlow(true)
        container.settings.setBlockScreenCapture(false)
        val row =
            ServerConfig(
                name = "Two sessions test",
                baseUrl = server.baseUrl,
                kind = ServerKind.OPENAI_COMPAT,
                dialect = Dialect.GENERIC,
                defaultModel = MODEL,
                cachedModels = listOf(ModelInfo(id = MODEL)),
            )
        container.servers.save(row)
        container.conversations.create(
            Conversation(id = plan, title = "Plan the week", serverId = row.id, modelId = MODEL),
        )
        container.conversations.create(
            Conversation(id = build, title = "Fix the build", serverId = row.id, modelId = MODEL),
        )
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
        const val MODEL = "two-sessions-model"
    }
}
