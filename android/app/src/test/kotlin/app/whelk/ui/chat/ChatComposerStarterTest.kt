package app.whelk.ui.chat

import org.junit.Assert.assertEquals
import org.junit.Test

class ChatComposerStarterTest {
    private val example = "Explain what stays on this machine, and what leaves it."

    @Test
    fun aFreshFirstRunComposerHoldsTheExamplePrompt() {
        assertEquals(example, composerInitialText(draft = null, current = "", initialStarter = example))
        assertEquals(example, composerInitialText(draft = "", current = "", initialStarter = example))
    }

    @Test
    fun aSavedDraftKeepsItsTextOverTheStarter() {
        assertEquals(
            "half a thought",
            composerInitialText(draft = "half a thought", current = "", initialStarter = example),
        )
    }

    @Test
    fun noStarterLeavesTheComposerEmpty() {
        assertEquals("", composerInitialText(draft = null, current = "", initialStarter = null))
        assertEquals("", composerInitialText(draft = "", current = "", initialStarter = ""))
    }
}
