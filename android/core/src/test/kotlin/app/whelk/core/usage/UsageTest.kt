package app.whelk.core.usage

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.whelk_core.ModelMetrics

class UsageTest {
    private fun metrics(
        model: String? = "gpt-4o",
        turns: UInt = 1u,
        erroredTurns: UInt = 0u,
        promptTokens: Long = 0,
        completionTokens: Long = 0,
    ) = ModelMetrics(
        server = null,
        model = model,
        turns = turns,
        erroredTurns = erroredTurns,
        promptTokens = promptTokens,
        completionTokens = completionTokens,
        totalTokens = promptTokens + completionTokens,
        latencySampleCount = 0u,
        totalLatencyMs = 0,
        ttftSampleCount = 0u,
        totalTtftMs = 0,
    )

    @Test
    fun an_unsampled_average_is_absent_rather_than_zero() {
        assertNull(Usage.averageMillis(total = 0, samples = 0u))
        assertEquals(250L, Usage.averageMillis(total = 500, samples = 2u))
    }

    @Test
    fun a_model_with_no_known_price_reads_as_no_estimate() {
        assertNull(Usage.spend(metrics(model = "qwen3-coder", promptTokens = 1_000_000)))
        assertNull(Usage.spend(metrics(model = null, promptTokens = 1_000_000)))
        assertEquals(2.50, Usage.spend(metrics(model = "gpt-4o", promptTokens = 1_000_000))!!, 1e-9)
    }

    @Test
    fun a_local_only_roster_shows_no_total() {
        assertNull(Usage.totalSpend(listOf(metrics(model = "qwen3-coder", promptTokens = 5_000))))
    }

    @Test
    fun the_error_rate_is_a_share_of_turns() {
        assertEquals(0.0, Usage.errorRate(metrics(turns = 4u, erroredTurns = 0u)), 1e-9)
        assertEquals(0.25, Usage.errorRate(metrics(turns = 4u, erroredTurns = 1u)), 1e-9)
        assertEquals(0.0, Usage.errorRate(metrics(turns = 0u)), 1e-9)
    }

    @Test
    fun the_checked_date_comes_from_the_core() {
        assertEquals(2026, Usage.pricesCheckedYear())
        assertEquals(7, Usage.pricesCheckedMonth())
    }
}
