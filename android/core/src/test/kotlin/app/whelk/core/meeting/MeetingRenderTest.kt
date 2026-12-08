package app.whelk.core.meeting

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.MeetingSegment
import uniffi.whelk_core.MeetingSide
import uniffi.whelk_core.meetingIsTwoSided
import uniffi.whelk_core.meetingSeed
import uniffi.whelk_core.meetingSystemPrompt
import uniffi.whelk_core.renderMeeting

class MeetingRenderTest {
    private fun segment(
        side: MeetingSide,
        text: String,
        atMs: Long,
    ) = MeetingSegment(side = side, text = text, atMs = atMs)

    @Test
    fun `one speaker is one line`() {
        val rendered =
            renderMeeting(
                listOf(
                    segment(MeetingSide.ME, "So the plan", 1),
                    segment(MeetingSide.ME, "is to ship it", 2),
                ),
            )
        assertEquals("Me: So the plan is to ship it", rendered)
    }

    @Test
    fun `the channels are merged by time, whatever order they settle in`() {
        val rendered =
            renderMeeting(
                listOf(
                    segment(MeetingSide.OTHERS, "Second.", 20),
                    segment(MeetingSide.ME, "First.", 10),
                ),
            )
        assertEquals("Me: First.\nOthers: Second.", rendered)
    }

    @Test
    fun `a microphone-only capture is not two-sided`() {
        val phone = listOf(segment(MeetingSide.ME, "Alone.", 1))
        assertFalse(meetingIsTwoSided(phone))
        assertTrue(
            meetingIsTwoSided(phone + segment(MeetingSide.OTHERS, "Not alone.", 2)),
        )
    }

    @Test
    fun `a failed summary keeps the transcript`() {
        assertEquals(
            "Meeting transcript (not summarized):\n\nMe: It happened.",
            meetingSeed(null, "Me: It happened."),
        )
    }

    @Test
    fun `the prompt asks for the same notes Apple asks for`() {
        val prompt = meetingSystemPrompt()
        assertTrue(prompt.contains("Decisions:"))
        assertTrue(prompt.contains("Never invent a name"))
    }
}
