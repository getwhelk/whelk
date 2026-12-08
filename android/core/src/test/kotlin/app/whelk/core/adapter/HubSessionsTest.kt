package app.whelk.core.adapter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HubSessionsTest {
    private fun sessions(body: String) = WhelkHubAdapter.parseSessions(body)

    @Test
    fun a_session_list_parses_including_an_absent_interval() {
        val list =
            sessions(
                """
                {"sessions":[
                  {"session_id":"ses_2","workspace":"~/proj","model":"qwen","looping":false,"loop_remaining":0,"loop_total":0,"scheduled":false,"awaiting_you":true,"turns":3},
                  {"session_id":"ses_1","workspace":"~","model":"llama","looping":true,"loop_remaining":2,"loop_total":5,"scheduled":true,"interval_secs":3600,"awaiting_you":false,"turns":7}
                ]}
                """.trimIndent(),
            )
        assertEquals(2, list.size)
        assertEquals("ses_2", list[0].sessionId)
        assertTrue(list[0].awaitingYou)
        assertNull(list[0].intervalSecs)
        assertEquals(3600L, list[1].intervalSecs)
        assertEquals(5, list[1].loopTotal)
        assertEquals(7, list[1].turns)
    }

    @Test
    fun a_row_without_a_session_id_is_skipped() {
        assertTrue(sessions("""{"sessions":[{"workspace":"~/w"}]}""").isEmpty())
    }

    @Test
    fun the_status_parses_and_defaults_to_idle() {
        val list =
            sessions(
                """
                {"sessions":[
                  {"session_id":"a","status":"working"},
                  {"session_id":"b"}
                ]}
                """.trimIndent(),
            )
        assertEquals("working", list[0].status)
        assertEquals("idle", list[1].status)
        assertNull(list[1].parentId)
    }

    @Test
    fun the_groups_nest_a_subagent_and_put_waiting_first() {
        val groups =
            WhelkHubAdapter.parseSessionGroups(
                """
                {"sessions":[
                  {"session_id":"chat","status":"idle"},
                  {"session_id":"run","status":"working"},
                  {"session_id":"sub","status":"waiting_for_you","parent_id":"run"},
                  {"session_id":"ask","status":"waiting_for_you"}
                ]}
                """.trimIndent(),
            )
        assertEquals(listOf("ask", "run", "chat"), groups.map { it.session.sessionId })
        val run = groups.first { it.session.sessionId == "run" }
        assertEquals(1, run.children.size)
        assertEquals("sub", run.children[0].sessionId)
    }

    @Test
    fun no_sessions_key_is_refused_rather_than_read_as_empty() {
        org.junit.Assert.assertThrows(AdapterException::class.java) { sessions("{}") }
    }
}
