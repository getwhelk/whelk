package app.whelk.ui.chat

import app.whelk.core.event.Role
import app.whelk.core.event.TokenUsage
import app.whelk.core.event.TranscriptMessage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MessageFooterTest {
    @Test
    fun theCollapsedFooterShowsTheModelAndHidesTheTokens() {
        val footer = messageFooterText("qwen2.5-coder", "on gpu-box", "512 tokens", 512, null, null)
        assertEquals("qwen2.5-coder", footer.collapsed)
        assertTrue(footer.collapsed.contains("qwen2.5-coder"))
        assertFalse(footer.collapsed.contains("tokens"))
        assertFalse(footer.collapsed.contains("tok/s"))
        assertFalse(footer.collapsed.contains("gpu-box"))
    }

    @Test
    fun theExpandedFooterAddsTheServerTokensAndRate() {
        val footer = messageFooterText("qwen2.5-coder", "on gpu-box", "512 tokens", 512, null, null)
        assertTrue(footer.expanded.contains("qwen2.5-coder"))
        assertTrue(footer.expanded.contains("on gpu-box"))
        assertTrue(footer.expanded.contains("512 tokens"))
        assertTrue(footer.expanded.contains("512 tok/s"))
    }

    @Test
    fun theExpandedFooterOmitsTheRateWhenItIsUnknown() {
        val footer = messageFooterText("qwen", null, "512 tokens", null, null, null)
        assertTrue(footer.expanded.contains("512 tokens"))
        assertFalse(footer.expanded.contains("tok/s"))
    }

    @Test
    fun theCollapsedFooterShowsStoppedOnCancelAndNotTheLengthLimit() {
        val footer = messageFooterText("qwen", null, null, null, "stopped", "stopped")
        assertTrue(footer.collapsed.contains("stopped"))
        assertFalse(footer.collapsed.contains("hit length limit"))
    }

    @Test
    fun theExpandedFooterShowsTheLengthLimitWhenReached() {
        val footer = messageFooterText("qwen", null, "512 tokens", null, null, "hit length limit")
        assertTrue(footer.expanded.contains("hit length limit"))
        assertFalse(footer.collapsed.contains("hit length limit"))
    }

    @Test
    fun aNaturalStopShowsNoStopLabelInEitherState() {
        val footer = messageFooterText("qwen", "on gpu-box", "512 tokens", 512, null, null)
        assertEquals("qwen", footer.collapsed)
        assertFalse(footer.collapsed.contains("stopped"))
        assertFalse(footer.expanded.contains("stopped"))
        assertFalse(footer.expanded.contains("hit length limit"))
    }

    @Test
    fun theRateComesFromTheCompletionTokensOverTheGenerationTime() {
        val message =
            TranscriptMessage(
                id = "a1",
                role = Role.ASSISTANT,
                usage = TokenUsage(completionTokens = 512, totalTokens = 522),
                firstDeltaAtMs = 1_000,
                endedAtMs = 2_000,
            )
        assertEquals(512, footerRate(message))
    }

    @Test
    fun theRateIsUnknownWithoutTiming() {
        val message =
            TranscriptMessage(
                id = "a1",
                role = Role.ASSISTANT,
                usage = TokenUsage(completionTokens = 512, totalTokens = 522),
            )
        assertNull(footerRate(message))
    }
}
