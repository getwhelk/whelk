package app.whelk.store

import android.os.Bundle
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.R
import app.whelk.WhelkActivity
import app.whelk.WhelkApplication
import app.whelk.core.adapter.ModelInfo
import app.whelk.core.event.Channel
import app.whelk.core.event.MessageDelta
import app.whelk.core.event.MessageEnd
import app.whelk.core.event.MessageStart
import app.whelk.core.event.Role
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.StopReason
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import kotlinx.coroutines.runBlocking
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File
import java.util.UUID

class PlayScreenshotCapture {
    private val arguments: Bundle = InstrumentationRegistry.getArguments()
    private val application = ApplicationProvider.getApplicationContext<WhelkApplication>()
    private val container get() = application.container

    private fun argument(
        name: String,
        fallback: String,
    ) = arguments.getString(name)?.takeIf { it.isNotBlank() } ?: fallback

    private val inferenceUrl = argument("whelkInferenceUrl", "http://10.0.2.2:41434")
    private val serverUrl = argument("whelkServerUrl", "http://10.0.2.2:41435")
    private val serverToken = argument("whelkServerToken", "dev-token")
    private val profile = argument("whelkProfile", "phone")

    private fun shotDirectory(): File {
        val root = application.getExternalFilesDir(null) ?: error("the app has no external files directory")
        return File(root, "play-screenshots/$profile").apply {
            deleteRecursively()
            mkdirs()
        }
    }

    @Test
    fun captureTheStory() {
        assumeTrue(
            "set the instrumentation argument whelkCapture=1 to capture the Play set",
            arguments.getString("whelkCapture") == "1",
        )
        runBlocking { seedTheRecord() }
        ActivityScenario.launch(WhelkActivity::class.java).use { scenario ->
            val screen = ScreenDriver(scenario, shotDirectory())
            screen.waitFor(OWN_MODEL_TITLE)
            screen.recordSystemBars()

            screen.tap(OWN_MODEL_TITLE)
            screen.type(OWN_MODEL_PROMPT)
            screen.tap(text(R.string.a11y_send))
            screen.waitFor("The harness is the durable asset.", timeoutMs = 30_000, scrolling = true)
            screen.shoot("chat")

            screen.back()
            screen.tap(text(R.string.new_chat))
            screen.waitFor(text(R.string.changes))
            screen.shoot("armed")

            screen.tap(text(R.string.arm_with_agent))
            screen.waitFor(text(R.string.arm_title))
            screen.shoot("arm")
            screen.tap(text(R.string.cancel))

            screen.type(TEST_PROMPT)
            screen.tap(text(R.string.a11y_send))
            screen.waitFor("Allow once", scrolling = true)
            screen.reveal("Reject")
            screen.shoot("approval")

            screen.press("Allow once")
            screen.waitFor("record::seal::refuses_a_wrong_key", timeoutMs = 30_000, scrolling = true)
            screen.shoot("output")
            screen.waitFor("All 214 tests pass.", timeoutMs = 30_000, scrolling = true)

            screen.type(DELEGATE_PROMPT)
            screen.tap(text(R.string.a11y_send))
            screen.waitFor("Both audits are done.", timeoutMs = 30_000, scrolling = true)
            screen.shoot("children")

            screen.back()
            screen.waitFor(OWN_MODEL_TITLE)
            screen.shoot("list")

            screen.tap(text(R.string.settings))
            screen.tap(text(R.string.sync_toggle_label))
            screen.tap(text(R.string.sync_now))
            screen.waitFor(text(R.string.sync_now_done))
            screen.pinToTop(text(R.string.sync_section).uppercase())
            screen.shoot("sync")
        }
    }

    private suspend fun seedTheRecord() {
        container.settings.setBlockScreenCapture(false)
        val studio =
            ServerConfig(
                name = "Mac Studio",
                baseUrl = inferenceUrl,
                kind = ServerKind.OPENAI_COMPAT,
                defaultModel = CHAT_MODEL,
                cachedModels = listOf(ModelInfo(id = CHAT_MODEL)),
            )
        container.servers.save(studio)
        container.servers.save(
            ServerConfig(
                name = "Whelk Server",
                baseUrl = serverUrl,
                kind = ServerKind.WHELK_DAEMON,
                defaultModel = AGENT_MODEL,
                cachedModels = listOf(ModelInfo(id = AGENT_MODEL)),
                workspace = WORKSPACE,
            ),
            apiKey = serverToken,
        )
        for ((title, exchange) in HISTORY) {
            val conversation =
                container.conversations.create(
                    Conversation(title = title, serverId = studio.id, modelId = CHAT_MODEL),
                )
            container.conversations.append(conversation.id, exchangeEvents(exchange.first, exchange.second))
        }
        container.conversations.create(
            Conversation(title = OWN_MODEL_TITLE, serverId = studio.id, modelId = CHAT_MODEL),
        )
    }

    private fun exchangeEvents(
        prompt: String,
        answer: String,
    ): List<SessionEvent> {
        val asked = UUID.randomUUID().toString()
        val answered = UUID.randomUUID().toString()
        return listOf(
            SessionEvent.Start(MessageStart(asked, Role.USER)),
            SessionEvent.Delta(MessageDelta(asked, Channel.TEXT, prompt)),
            SessionEvent.End(MessageEnd(asked, StopReason.NATURAL)),
            SessionEvent.Start(MessageStart(answered, Role.ASSISTANT, model = CHAT_MODEL)),
            SessionEvent.Delta(MessageDelta(answered, Channel.TEXT, answer)),
            SessionEvent.End(MessageEnd(answered, StopReason.NATURAL)),
            SessionEvent.Done,
        )
    }

    private fun text(id: Int) = application.getString(id)

    private companion object {
        const val CHAT_MODEL = "qwen3-14b"
        const val AGENT_MODEL = "whelk/general"
        const val WORKSPACE = "~/Projects/tidewater"
        const val OWN_MODEL_TITLE = "How the record works"
        const val OWN_MODEL_PROMPT = "Explain how an append-only record works."
        const val TEST_PROMPT = "Run the tests and tell me what fails."
        const val DELEGATE_PROMPT = "Audit the error handling and the skipped tests."
        val HISTORY =
            listOf(
                "Tide tables for the weekend" to
                    ("When is high water on Saturday?" to "High water is at 06:12 and 18:34."),
                "Draft the release notes" to
                    ("Draft three lines for the release notes." to "Here are three short lines for the release."),
                "Plan the garden beds" to
                    ("What grows well in partial shade?" to "Lettuce, chard and mint all grow in partial shade."),
            )
    }
}
