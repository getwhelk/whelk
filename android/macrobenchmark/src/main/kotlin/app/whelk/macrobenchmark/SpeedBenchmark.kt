package app.whelk.macrobenchmark

import android.content.Intent
import androidx.benchmark.macro.CompilationMode
import androidx.benchmark.macro.ExperimentalMetricApi
import androidx.benchmark.macro.FrameTimingMetric
import androidx.benchmark.macro.MacrobenchmarkScope
import androidx.benchmark.macro.StartupMode
import androidx.benchmark.macro.StartupTimingMetric
import androidx.benchmark.macro.TraceSectionMetric
import androidx.benchmark.macro.junit4.MacrobenchmarkRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.Direction
import androidx.test.uiautomator.Until
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@OptIn(ExperimentalMetricApi::class)
@RunWith(AndroidJUnit4::class)
class SpeedBenchmark {
    @get:Rule
    val rule = MacrobenchmarkRule()

    @Test
    fun launch() =
        rule.measureRepeated(
            packageName = PACKAGE,
            metrics = listOf(StartupTimingMetric(), TraceSectionMetric(OPEN_RECORD)),
            compilationMode = CompilationMode.None(),
            startupMode = StartupMode.COLD,
            iterations = ITERATIONS,
            setupBlock = { seed() },
        ) {
            startActivityAndWait()
            device.wait(Until.hasObject(By.text(TITLE)), WAIT_MILLIS)
        }

    @Test
    fun openLongConversation() =
        rule.measureRepeated(
            packageName = PACKAGE,
            metrics = listOf(TraceSectionMetric(OPEN_CONVERSATION), FrameTimingMetric()),
            compilationMode = CompilationMode.None(),
            iterations = ITERATIONS,
            setupBlock = {
                seed()
                killProcess()
                startActivityAndWait()
                device.wait(Until.hasObject(By.text(TITLE)), WAIT_MILLIS)
            },
        ) {
            device.findObject(By.text(TITLE)).click()
            device.wait(Until.hasObject(By.textContains(SEEDED_TEXT)), WAIT_MILLIS)
            device.waitForIdle()
        }

    @Test
    fun streamReply() =
        rule.measureRepeated(
            packageName = PACKAGE,
            metrics =
                listOf(
                    FrameTimingMetric(),
                    TraceSectionMetric(FLUSH_TO_FRAME, TraceSectionMetric.Mode.Average),
                    TraceSectionMetric(FOLD_FLUSH, TraceSectionMetric.Mode.Average),
                    TraceSectionMetric(MARKDOWN_PARSE, TraceSectionMetric.Mode.Sum),
                ),
            compilationMode = CompilationMode.None(),
            iterations = ITERATIONS,
            setupBlock = {
                device.executeShellCommand("pm clear $PACKAGE")
                seed()
                killProcess()
                startActivityAndWait()
                device.wait(Until.hasObject(By.text(TITLE)), WAIT_MILLIS)
                device.findObject(By.text(TITLE)).click()
                device.wait(Until.hasObject(By.textContains(SEEDED_TEXT)), WAIT_MILLIS)
                device.wait(Until.hasObject(By.clazz(EDIT_TEXT)), WAIT_MILLIS)
                device.findObject(By.clazz(EDIT_TEXT)).text = PROMPT
                if (device.wait(Until.hasObject(By.pkg(KEYBOARD)), WAIT_FOR_KEYBOARD_MILLIS)) device.pressBack()
            },
        ) {
            device.findObject(By.desc(SEND)).click()
            device.wait(Until.hasObject(By.text(STOP)), WAIT_MILLIS)
            device.findObject(By.scrollable(true)).scroll(Direction.DOWN, 1f)
            device.wait(Until.gone(By.text(STOP)), REPLY_MILLIS)
        }

    private fun MacrobenchmarkScope.seed() {
        val arguments = InstrumentationRegistry.getArguments()
        val launch =
            InstrumentationRegistry
                .getInstrumentation()
                .context.packageManager
                .getLaunchIntentForPackage(PACKAGE)
                ?: error("$PACKAGE is not installed. Install the benchmark build of the app first.")
        val intent =
            Intent(launch)
                .putExtra("whelk-seed-long-conversation", arguments.getString("whelkSeedMessages", "2000").toInt())
                .putExtra("whelk-seed-server", arguments.getString("whelkMockServer", "http://10.0.2.2:41234"))
                .putExtra("whelk-seed-model", "whelk/mock-7b")
        startActivityAndWait(intent)
        device.wait(Until.hasObject(By.text(TITLE)), WAIT_MILLIS)
        pressHome()
    }

    private companion object {
        const val PACKAGE = "app.whelk.Whelk"
        const val TITLE = "Long conversation"
        const val SEEDED_TEXT = "The record keeps every word"
        const val LONG_REPLY_TRIGGER = "!long"
        const val PROMPT = "$LONG_REPLY_TRIGGER Show me the record in code."
        const val KEYBOARD = "com.google.android.inputmethod.latin"
        const val WAIT_FOR_KEYBOARD_MILLIS = 2_000L
        const val SEND = "Send"
        const val STOP = "Stop"
        const val EDIT_TEXT = "android.widget.EditText"
        const val OPEN_RECORD = "whelk.open-record"
        const val OPEN_CONVERSATION = "whelk.open-conversation"
        const val FLUSH_TO_FRAME = "whelk.flush-to-frame"
        const val FOLD_FLUSH = "whelk.fold-flush"
        const val MARKDOWN_PARSE = "whelk.markdown-parse"
        const val ITERATIONS = 5
        const val WAIT_MILLIS = 20_000L
        const val REPLY_MILLIS = 60_000L
    }
}
