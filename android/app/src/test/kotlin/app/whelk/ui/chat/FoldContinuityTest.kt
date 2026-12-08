package app.whelk.ui.chat

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FoldContinuityTest {
    @Test
    fun firstCompositionLandsOnTheEnd() {
        assertTrue(
            FoldContinuity.scrollsToEnd(initialScrollDone = false, isStreaming = false, restedAtEnd = false),
        )
    }

    @Test
    fun recreationKeepsARestoredMidHistoryPosition() {
        assertFalse(
            FoldContinuity.scrollsToEnd(initialScrollDone = true, isStreaming = false, restedAtEnd = false),
        )
    }

    @Test
    fun streamingAtTheEndStillFollowsAfterRecreation() {
        assertTrue(
            FoldContinuity.scrollsToEnd(initialScrollDone = true, isStreaming = true, restedAtEnd = true),
        )
    }

    @Test
    fun streamingWhileScrolledUpDoesNotDragBack() {
        assertFalse(
            FoldContinuity.scrollsToEnd(initialScrollDone = true, isStreaming = true, restedAtEnd = false),
        )
    }

    @Test
    fun aMessageThatArrivesAfterASendCountsAsTheOwnSend() {
        assertTrue(FoldContinuity.followsOwnSend(sentFromSize = 2000, currentSize = 2001))
    }

    @Test
    fun noSendMeansNoForcedFollow() {
        assertFalse(FoldContinuity.followsOwnSend(sentFromSize = null, currentSize = 2001))
    }

    @Test
    fun aSendStillWaitingForItsMessageDoesNotFollowYet() {
        assertFalse(FoldContinuity.followsOwnSend(sentFromSize = 2000, currentSize = 2000))
    }
}
