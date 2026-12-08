package app.whelk.ui

import app.whelk.core.event.CardEdit
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.SessionEventSerializer
import app.whelk.core.event.WhelkJson
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.LoggedEvent
import uniffi.whelk_core.boardEditNote
import uniffi.whelk_core.boardItemValue
import uniffi.whelk_core.foldBoard

class BoardTest {
    @Test
    fun theCoreFoldsTheEditThisClientWrites() {
        val args = """{"card":"steps","kind":"checklist","title":"Steps","items":["Write docs"]}"""
        val pinned =
            listOf(
                """{"type":"tool_call_start","tool_call_id":"t1","message_id":"a1","name":"card_pin"}""",
                """{"type":"tool_call_update","tool_call_id":"t1","arguments_fragment":${WhelkJson.encodeToString(
                    args,
                )}}""",
                """{"type":"tool_call_end","tool_call_id":"t1","status":"completed"}""",
            )
        val edit = SessionEvent.Edited(CardEdit("steps", 0, boardItemValue(true)))
        val rows =
            (pinned + WhelkJson.encodeToString(SessionEventSerializer, edit)).map { LoggedEvent("c1", 1, it) }
        assertTrue(
            foldBoard(rows)
                .single()
                .items
                .single()
                .done,
        )
        assertTrue(boardEditNote(rows)!!.contains("ticked \"Write docs\""))
    }
}
