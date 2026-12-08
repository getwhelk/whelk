package app.whelk.ui

import app.whelk.core.event.Role
import app.whelk.core.event.Segment
import app.whelk.core.event.ToolCallStatus
import app.whelk.core.event.ToolCallView
import app.whelk.core.event.TranscriptMessage
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.whelk_core.DocumentArtifact
import uniffi.whelk_core.DocumentRevision
import uniffi.whelk_core.PatchLineKind

class DocumentCardsTest {
    @Test
    fun aCompletedWriteShowsItsCardUnderTheReply() {
        val arguments = """{"document":"plan","title":"Plan","markdown":"# One"}"""
        val message =
            TranscriptMessage(
                id = "a1",
                role = Role.ASSISTANT,
                segments =
                    listOf(
                        Segment.Tool(ToolCallView("t1", "document_write", arguments, ToolCallStatus.COMPLETED)),
                        Segment.Tool(ToolCallView("t2", "document_write", arguments, ToolCallStatus.FAILED)),
                    ),
            )
        assertEquals(listOf("plan"), documentCards(message).map { it.documentId })
    }

    @Test
    fun theRevisionLinkStepsBackAndWrapsToTheNewest() {
        assertEquals(1, previousRevision(index = 2, last = 2))
        assertEquals(0, previousRevision(index = 1, last = 2))
        assertEquals(2, previousRevision(index = 0, last = 2))
    }

    @Test
    fun theChangesPaneComparesARevisionWithTheOneBefore() {
        val document = document("a\nb", "a\nc")
        assertEquals(
            listOf(PatchLineKind.ADDITION to "a", PatchLineKind.ADDITION to "b"),
            revisionChanges(document, 0).map { it.kind to it.text },
        )
        assertEquals(
            listOf(
                PatchLineKind.CONTEXT to "a",
                PatchLineKind.ADDITION to "c",
                PatchLineKind.DELETION to "b",
            ),
            revisionChanges(document, 1).map { it.kind to it.text },
        )
    }

    private fun document(vararg revisions: String) =
        DocumentArtifact(
            conversationId = "c1",
            documentId = "plan",
            title = "Plan",
            revisions =
                revisions.mapIndexed { n, markdown ->
                    DocumentRevision("Plan", markdown, "m$n", "t$n", n.toLong())
                },
        )
}
