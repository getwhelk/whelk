package app.whelk.store

import android.accessibilityservice.AccessibilityService
import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File

class ScreenDriver<A : Activity>(
    private val scenario: ActivityScenario<A>,
    private val shots: File,
) {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val automation = instrumentation.uiAutomation

    fun waitFor(
        text: String,
        timeoutMs: Long = 15_000,
        scrolling: Boolean = false,
    ): AccessibilityNodeInfo {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (SystemClock.uptimeMillis() < deadline) {
            find(text)?.let { return it }
            if (scrolling) scrollForward()
            SystemClock.sleep(POLL_MS)
        }
        shoot("failed-waiting")
        File(shots, "failed-waiting.txt").writeText(describe())
        error("\"$text\" did not appear within ${timeoutMs / 1000} seconds. The screen is in failed-waiting.png")
    }

    fun tap(text: String) {
        val node = scrollTo(text)
        val target = generateSequence(node) { it.parent }.firstOrNull { it.isClickable } ?: node
        if (!target.performAction(AccessibilityNodeInfo.ACTION_CLICK)) touch(target)
        settle()
    }

    fun reveal(text: String) {
        scrollTo(text)
    }

    fun press(text: String) {
        touch(scrollTo(text))
    }

    fun type(text: String) {
        val node =
            all(root()).filter { it.isEditable }.maxByOrNull { bounds(it).top } ?: error("no text field on the screen")
        val arguments =
            Bundle().apply {
                putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text)
            }
        if (!node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments)) {
            touch(node)
            instrumentation.sendStringSync(text)
        }
        settle()
        hideKeyboard()
    }

    private fun touch(node: AccessibilityNodeInfo) {
        val x = bounds(node).exactCenterX()
        val y = bounds(node).exactCenterY()
        val down = SystemClock.uptimeMillis()
        listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP).forEach { action ->
            val event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0)
            event.source = InputDevice.SOURCE_TOUCHSCREEN
            check(automation.injectInputEvent(event, true)) { "the touch at $x, $y was not delivered" }
            event.recycle()
            SystemClock.sleep(PRESS_MS)
        }
        settle()
    }

    fun scrollTo(text: String): AccessibilityNodeInfo {
        repeat(SCROLL_ATTEMPTS) {
            val node = find(text)
            if (node != null && wellOnScreen(node)) return node
            scrollForward()
            settle()
        }
        return waitFor(text)
    }

    private fun wellOnScreen(node: AccessibilityNodeInfo): Boolean {
        val area = bounds(scroller())
        return node.isVisibleToUser && bounds(node).bottom <= area.top + area.height() * ON_SCREEN_FRACTION
    }

    private fun scroller(): AccessibilityNodeInfo =
        all(root()).filter { it.isScrollable }.maxByOrNull { bounds(it).width() * bounds(it).height() } ?: root()

    private fun scrollForward() {
        if (scroller().performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)) return
        swipeUp()
    }

    private fun swipeUp() {
        val area = bounds(scroller())
        drag(
            area.exactCenterX(),
            area.top + area.height() * SWIPE_FROM,
            area.top + area.height() * SWIPE_TO,
        )
    }

    fun pinToTop(text: String) {
        val label = bounds(scrollBackTo(text))
        val area = bounds(scroller())
        drag(label.exactCenterX(), label.exactCenterY(), area.top + area.height() * PIN_AT)
        settle()
    }

    private fun scrollBackTo(text: String): AccessibilityNodeInfo {
        repeat(SCROLL_ATTEMPTS) {
            find(text)?.let { return it }
            scroller().performAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD)
            settle()
        }
        return waitFor(text)
    }

    private fun drag(
        x: Float,
        from: Float,
        to: Float,
    ) {
        val down = SystemClock.uptimeMillis()

        fun send(
            action: Int,
            y: Float,
        ) {
            val event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0)
            event.source = InputDevice.SOURCE_TOUCHSCREEN
            automation.injectInputEvent(event, true)
            event.recycle()
        }
        send(MotionEvent.ACTION_DOWN, from)
        for (step in 1..SWIPE_STEPS) {
            SystemClock.sleep(SWIPE_STEP_MS)
            send(MotionEvent.ACTION_MOVE, from + (to - from) * step / SWIPE_STEPS)
        }
        SystemClock.sleep(SWIPE_HOLD_MS)
        send(MotionEvent.ACTION_UP, to)
    }

    fun back() {
        automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
        settle()
    }

    fun hideKeyboard() {
        scenario.onActivity { activity ->
            WindowCompat
                .getInsetsController(activity.window, activity.window.decorView)
                .hide(WindowInsetsCompat.Type.ime())
        }
        SystemClock.sleep(KEYBOARD_MS)
    }

    fun recordSystemBars() {
        scenario.onActivity { activity ->
            val insets =
                ViewCompat
                    .getRootWindowInsets(activity.window.decorView)
                    ?.getInsets(WindowInsetsCompat.Type.systemBars())
                    ?: error("the window reports no system bar insets")
            File(shots, "system-bars.txt").writeText("${insets.top} ${insets.bottom}\n")
        }
    }

    fun shoot(name: String) {
        hideKeyboard()
        SystemClock.sleep(SHOT_SETTLE_MS)
        val screen = automation.takeScreenshot() ?: error("the screen could not be captured for $name")
        File(shots, "$name.png").outputStream().use { screen.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun settle() {
        SystemClock.sleep(SETTLE_MS)
    }

    private fun root(): AccessibilityNodeInfo {
        repeat(ROOT_ATTEMPTS) {
            automation.rootInActiveWindow?.let { return it }
            SystemClock.sleep(POLL_MS)
        }
        error("the app has no window to read")
    }

    private fun find(text: String): AccessibilityNodeInfo? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        val root = automation.rootInActiveWindow ?: return null
        val matches = all(root).filter { label(it).contains(text) }.toList()
        return matches.firstOrNull { it.text?.toString() == text || it.contentDescription?.toString() == text }
            ?: matches.firstOrNull()
    }

    private fun label(node: AccessibilityNodeInfo): String = "${node.text ?: ""}\n${node.contentDescription ?: ""}"

    private fun all(node: AccessibilityNodeInfo): Sequence<AccessibilityNodeInfo> =
        sequence {
            yield(node)
            for (index in 0 until node.childCount) {
                node.getChild(index)?.let { yieldAll(all(it)) }
            }
        }

    private fun describe(): String =
        all(root()).joinToString("\n") { node ->
            val text = label(node).replace("\n", " | ")
            "${node.className} editable=${node.isEditable} focused=${node.isFocused} ${bounds(node)} $text"
        }

    private fun bounds(node: AccessibilityNodeInfo): Rect = Rect().also { node.getBoundsInScreen(it) }

    private companion object {
        const val POLL_MS = 200L
        const val SETTLE_MS = 400L
        const val KEYBOARD_MS = 900L
        const val PRESS_MS = 80L
        const val ON_SCREEN_FRACTION = 0.9f
        const val PIN_AT = 0.04f
        const val SWIPE_FROM = 0.7f
        const val SWIPE_TO = 0.4f
        const val SWIPE_STEPS = 20
        const val SWIPE_STEP_MS = 16L
        const val SWIPE_HOLD_MS = 300L
        const val SHOT_SETTLE_MS = 700L
        const val SCROLL_ATTEMPTS = 30
        const val ROOT_ATTEMPTS = 50
    }
}
