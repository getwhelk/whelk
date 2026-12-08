package app.whelk.models

import app.whelk.core.adapter.AdapterError
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AgentClientTest {
    private fun transport(vararg routes: Pair<String, HttpReply>): HttpTransport =
        HttpTransport { method, url, _, body ->
            routes.toMap()["$method ${url.substringAfter("//")}${if (body != null) " $body" else ""}"]
                ?: routes.toMap()["$method ${url.substringAfter("//")}"]
                ?: throw TransportFailure(AdapterError.Network(AdapterError.Kind.CANNOT_CONNECT, "refused"))
        }

    @Test
    fun agentsDecodeTheListWithNameMascotAndWorkspaces() {
        val json =
            """
            {"agents":[
              {"id":"tuck","name":"Tuck","mascot":"crab","soul":"Be careful.","workspaces":["/w"],
               "created_at":1700000000,"updated_at":1700000001},
              {"id":"scout","name":"Scout"}
            ]}
            """.trimIndent()
        val agents = AgentClient("http://h", null, transport("GET h/agents" to HttpReply(200, json))).agents()
        assertEquals(2, agents.size)
        assertEquals("tuck", agents[0].id)
        assertEquals("crab", agents[0].mascot)
        assertEquals(listOf("/w"), agents[0].workspaces)
        assertEquals("Scout", agents[1].name)
        assertEquals("", agents[1].soul)
    }

    @Test
    fun openConversationReturnsTheSessionId() {
        val id =
            AgentClient(
                "http://h",
                null,
                transport("POST h/agents/tuck/conversation" to HttpReply(200, """{"session_id":"ses_7"}""")),
            ).openConversation("tuck")
        assertEquals("ses_7", id)
    }

    @Test
    fun habitsDecodeTheCadenceAndTheLastOutcome() {
        val json =
            """
            {"habits":[
              {"id":"morning","agent":"tuck","prompt":"what is due",
               "cadence":{"every":"daily","minute_of_day":480},"offset_minutes":-60,
               "paused":false,"created_at":1700000000,"last_run_at":1700086400,"last_outcome":"posted"}
            ]}
            """.trimIndent()
        val habits =
            AgentClient(
                "http://h",
                null,
                transport("GET h/agents/tuck/habits" to HttpReply(200, json)),
            ).habits("tuck")
        assertEquals(1, habits.size)
        assertEquals("daily", habits[0].cadence.every)
        assertEquals(480, habits[0].cadence.minuteOfDay)
        assertEquals(-60L, habits[0].offsetMinutes)
        assertEquals("posted", habits[0].lastOutcome)
    }

    @Test
    fun addMemoryDecodesTheStoredEntry() {
        val entry =
            AgentClient(
                "http://h",
                null,
                transport("POST h/agents/tuck/memory" to HttpReply(200, """{"id":4,"text":"a fact","tags":[]}""")),
            ).addMemory("tuck", "a fact")
        assertEquals(4L, entry.id)
        assertEquals("a fact", entry.text)
    }

    @Test
    fun pauseSendsTheBooleanInBothDirections() {
        val client =
            AgentClient(
                "http://h",
                null,
                transport(
                    """POST h/agents/tuck/habits/morning/pause {"paused":true}""" to
                        HttpReply(
                            200,
                            """{"id":"morning","agent":"tuck","prompt":"p","cadence":{"every":"daily"},"paused":true}""",
                        ),
                    """POST h/agents/tuck/habits/morning/pause {"paused":false}""" to
                        HttpReply(
                            200,
                            """{"id":"morning","agent":"tuck","prompt":"p","cadence":{"every":"daily"},"paused":false}""",
                        ),
                ),
            )
        assertTrue(client.pauseHabit("tuck", "morning", true).paused)
        assertFalse(client.pauseHabit("tuck", "morning", false).paused)
    }

    @Test
    fun forgetMemoryReturnsTheRemovedIds() {
        val removed =
            AgentClient(
                "http://h",
                null,
                transport("DELETE h/agents/tuck/memory/4" to HttpReply(200, """{"removed":[4,5]}""")),
            ).forgetMemory("tuck", 4)
        assertEquals(listOf(4L, 5L), removed)
    }

    @Test
    fun aRefusedCallRaisesTheServersOwnSentence() {
        val failure =
            runCatching {
                AgentClient(
                    "http://h",
                    null,
                    transport("GET h/agents" to HttpReply(403, """{"error":"a seat is required."}""")),
                ).agents()
            }.exceptionOrNull() as TransportFailure
        assertEquals(AdapterError.Http(403, "a seat is required."), failure.error)
        assertTrue(failure.error is AdapterError.Http)
    }
}
