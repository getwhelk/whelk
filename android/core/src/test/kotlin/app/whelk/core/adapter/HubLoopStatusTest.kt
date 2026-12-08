package app.whelk.core.adapter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class HubLoopStatusTest {
    private fun parse(body: String): WhelkHubAdapter.LoopStatus = WhelkHubAdapter.parseLoopStatus(body)

    @Test
    fun the_whole_body_parses() {
        val status =
            parse(
                """
                {"active":true,"remaining":3,"total":5,"spent_micros":1250000,
                 "spend_cap_micros":5000000,"loop_spent_micros":250000,
                 "rule_flags":["PAID-001: first paid call"],"hooks_run":["scan"]}
                """.trimIndent(),
            )
        assertTrue(status.active)
        assertEquals(1_250_000L, status.spentMicros)
        assertEquals(5_000_000L, status.spendCapMicros)
        assertEquals(250_000L, status.loopSpentMicros)
        assertEquals(listOf("PAID-001: first paid call"), status.ruleFlags)
        assertEquals(listOf("scan"), status.hooksRun)
    }

    @Test
    fun a_zero_cap_is_not_the_same_as_no_cap() {
        assertEquals(0L, parse("""{"active":true,"spend_cap_micros":0}""").spendCapMicros)
        assertNull(parse("""{"active":false,"spend_cap_micros":null}""").spendCapMicros)
        assertNull(parse("""{"active":false}""").spendCapMicros)
    }

    @Test
    fun a_finished_loop_still_reports_what_the_session_spent() {
        val status = parse("""{"active":false,"spent_micros":900000,"loop_spent_micros":null}""")
        assertEquals(900_000L, status.spentMicros)
        assertNull(status.loopSpentMicros)
        assertFalse(status.active)
    }

    @Test
    fun a_hub_that_predates_the_newer_fields_still_parses() {
        val status = parse("""{"active":false,"remaining":0,"total":0,"spent_micros":42}""")
        assertEquals(42L, status.spentMicros)
        assertTrue(status.ruleFlags.isEmpty())
        assertTrue(status.hooksRun.isEmpty())
    }

    @Test
    fun a_hub_that_reports_no_spend_reads_as_unknown_not_zero() {
        val status = parse("""{"active":true,"remaining":2,"total":5}""")
        assertNull(status.spentMicros)
        assertTrue(status.active)

        assertEquals(0L, parse("""{"active":true,"spent_micros":0}""").spentMicros)
        assertNull(parse("""{"active":false,"spent_micros":null}""").spentMicros)
    }

    @Test
    fun a_wrong_typed_spend_is_refused() {
        assertThrows(AdapterException::class.java) {
            parse("""{"active":true,"spent_micros":"1250000"}""")
        }
    }
}
