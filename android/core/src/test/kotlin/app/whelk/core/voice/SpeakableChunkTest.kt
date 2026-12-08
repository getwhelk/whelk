package app.whelk.core.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.whelk_core.speakableChunk
import uniffi.whelk_core.speakableTail

class SpeakableChunkTest {
    @Test
    fun `a half-written clause is not spoken yet`() {
        assertNull(speakableChunk("The answer is", 0u))
    }

    @Test
    fun `a finished sentence is spoken and the fragment waits`() {
        val chunk = speakableChunk("One. Two", 0u)!!
        assertEquals("One.", chunk.text)
        assertEquals(4u, chunk.spokenPrefix)
    }

    @Test
    fun `a growing reply is never spoken twice`() {
        val first = speakableChunk("One. ", 0u)!!
        val second = speakableChunk("One. Two. ", first.spokenPrefix)!!
        assertEquals("Two.", second.text)
    }

    @Test
    fun `the tail speaks an ending that never got its punctuation`() {
        val spoken = speakableChunk("Ready. Set", 0u)!!
        val tail = speakableTail("Ready. Set", spoken.spokenPrefix)!!
        assertEquals("Set", tail.text)
        assertNull(speakableTail("Ready. Set", tail.spokenPrefix))
    }

    @Test
    fun `the prefix survives a reply that opens with an emoji`() {
        val chunk = speakableChunk("🐚 Hello. Next", 0u)!!
        assertEquals("🐚 Hello.", chunk.text)
        assertEquals("Next", speakableTail("🐚 Hello. Next", chunk.spokenPrefix)!!.text)
    }
}
