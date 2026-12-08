package app.whelk.core.adapter

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Base64

class SyncClientTest {
    @Test
    fun a_cursor_parses_and_a_bad_answer_is_null() {
        assertEquals(0L, SyncClient.parseCursor("""{"cursor":0}"""))
        assertEquals(5L, SyncClient.parseCursor("""{"cursor":5}"""))
        assertNull(SyncClient.parseCursor("not json"))
        assertNull(SyncClient.parseCursor("{}"))
    }

    @Test
    fun a_link_parses_and_an_empty_or_absent_one_is_null() {
        assertEquals("L1", SyncClient.parseLink("""{"link":"L1"}"""))
        assertNull(SyncClient.parseLink("{}"))
        assertNull(SyncClient.parseLink("""{"link":""}"""))
    }

    @Test
    fun a_slot_tells_empty_from_present_from_unparseable() {
        assertTrue(SyncClient.parseSlot("""{"data":null}""").getOrThrow() == null)
        val hi = Base64.getEncoder().encodeToString("hi".toByteArray())
        assertArrayEquals("hi".toByteArray(), SyncClient.parseSlot("""{"data":"$hi"}""").getOrThrow())
        assertTrue(SyncClient.parseSlot("{}").isFailure)
        assertTrue(SyncClient.parseSlot("not json").isFailure)
    }

    @Test
    fun segments_decode_their_tags_seq_and_sealed_bytes_and_the_next_cursor() {
        val sealed = Base64.getEncoder().encodeToString(byteArrayOf(1, 2, 3))
        val conversation = "1".repeat(64)
        val device = "2".repeat(64)
        val body =
            """{"segments":[{"cursor":1,"conversation":"$conversation","device":"$device","seq":2,"sealed":"$sealed"}],"next":2}"""
        val (segments, next) = SyncClient.parseSegments(body)!!
        assertEquals(2L, next)
        assertEquals(1, segments.size)
        assertEquals(1L, segments[0].cursor)
        assertEquals(conversation, segments[0].conversationTag)
        assertEquals(2L, segments[0].seq)
        assertArrayEquals(byteArrayOf(1, 2, 3), segments[0].sealed)
    }

    @Test
    fun a_page_without_a_next_cursor_is_null() {
        assertNull(SyncClient.parseSegments("""{"segments":[]}"""))
    }
}
