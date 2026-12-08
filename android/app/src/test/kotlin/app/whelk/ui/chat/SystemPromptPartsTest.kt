package app.whelk.ui.chat

import app.whelk.core.storage.Project
import app.whelk.core.storage.ProjectFile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.whelk_core.composeSystemPrompt

class SystemPromptPartsTest {
    private fun file(
        filename: String,
        content: String,
    ) = ProjectFile(projectId = "p", filename = filename, content = content)

    @Test
    fun aConversationInAProjectKeepsItsOwnPrompt() {
        val composed =
            composeSystemPrompt(
                systemPromptParts(
                    conversation = "Answer in French.",
                    appDefault = "Answer briefly.",
                    project = Project(id = "p", name = "Whelk", systemPrompt = "Be terse."),
                    files = listOf(file("spec.md", "SPEC BODY")),
                ),
            )
        assertEquals(
            "Be terse.\n\n" +
                "<file name=\"spec.md\">\nSPEC BODY\n</file>\n\n" +
                "Answer in French.",
            composed,
        )
    }

    @Test
    fun aConversationInAProjectWithNoPromptOfItsOwnKeepsTheApplicationDefault() {
        val composed =
            composeSystemPrompt(
                systemPromptParts(
                    conversation = null,
                    appDefault = "Answer briefly.",
                    project = Project(id = "p", name = "Whelk", systemPrompt = "Be terse."),
                    files = emptyList(),
                ),
            )
        assertEquals("Be terse.\n\nAnswer briefly.", composed)
    }

    @Test
    fun aConversationOutsideAProjectIsItsOwnPromptOverTheDefault() {
        assertEquals(
            "Answer in French.",
            composeSystemPrompt(
                systemPromptParts(
                    conversation = "Answer in French.",
                    appDefault = "Answer briefly.",
                    project = null,
                    files = emptyList(),
                ),
            ),
        )
        assertEquals(
            "Answer briefly.",
            composeSystemPrompt(
                systemPromptParts(
                    conversation = "   ",
                    appDefault = "Answer briefly.",
                    project = null,
                    files = emptyList(),
                ),
            ),
        )
    }

    @Test
    fun nothingSetComposesNothing() {
        assertNull(
            composeSystemPrompt(
                systemPromptParts(
                    conversation = null,
                    appDefault = "",
                    project = null,
                    files = emptyList(),
                ),
            ),
        )
    }
}
