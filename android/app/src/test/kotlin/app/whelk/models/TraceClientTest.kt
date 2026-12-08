package app.whelk.models

import app.whelk.core.adapter.AdapterError
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TraceClientTest {
    private fun transport(vararg routes: Pair<String, HttpReply>): HttpTransport =
        HttpTransport { method, url, _, body ->
            routes.toMap()["$method ${url.substringAfter("//")}${if (body != null) " $body" else ""}"]
                ?: routes.toMap()["$method ${url.substringAfter("//")}"]
                ?: throw TransportFailure(AdapterError.Network(AdapterError.Kind.CANNOT_CONNECT, "refused"))
        }

    @Test
    fun theTraceDecodesItsTurnsAndToolCalls() {
        val json =
            """
            {"session_id":"ses_7","turns":[
              {"message_id":"m1","started_at_ms":1700000000000,"ended_at_ms":1700000002000,
               "model":"qwen2.5","server":"studio","stop_reason":"end_turn",
               "tokens":{"prompt_tokens":120,"completion_tokens":48,"total_tokens":168},
               "tool_calls":[
                 {"tool_call_id":"c1","name":"grep","connector":"workspace","duration_ms":35,
                  "status":"ok","rung":"read","approval_requested":false},
                 {"tool_call_id":"c2","name":"browse","duration_ms":210,
                  "status":"refused","rung":"every_action","approval_requested":true}
               ],
               "errors":[],"reverts":["undid a write to notes.md"]}
            ]}
            """.trimIndent()
        val trace =
            TraceClient(
                "http://h",
                null,
                transport("GET h/session/ses_7/trace" to HttpReply(200, json)),
            ).trace("ses_7")
        assertEquals("ses_7", trace.sessionId)
        assertEquals(1, trace.turns.size)
        val turn = trace.turns[0]
        assertEquals("qwen2.5", turn.model)
        assertEquals("end_turn", turn.stopReason)
        assertEquals(168L, turn.tokens?.totalTokens)
        assertEquals(2, turn.toolCalls.size)
        assertEquals("read", turn.toolCalls[0].rung)
        assertEquals("ok", turn.toolCalls[0].status)
        assertFalse(turn.toolCalls[0].approvalRequested)
        assertEquals("refused", turn.toolCalls[1].status)
        assertTrue(turn.toolCalls[1].approvalRequested)
        assertEquals(listOf("undid a write to notes.md"), turn.reverts)
    }

    @Test
    fun aRefusedCallRaisesTheServersOwnSentence() {
        val failure =
            runCatching {
                TraceClient(
                    "http://h",
                    null,
                    transport("GET h/session/ses_7/trace" to HttpReply(403, """{"error":"a seat is required."}""")),
                ).trace("ses_7")
            }.exceptionOrNull() as TransportFailure
        assertEquals(AdapterError.Http(403, "a seat is required."), failure.error)
        assertTrue(failure.error is AdapterError.Http)
    }
}
