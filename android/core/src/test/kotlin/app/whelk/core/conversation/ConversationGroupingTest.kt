package app.whelk.core.conversation

import app.whelk.core.storage.Conversation
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.DayBucket

class ConversationGroupingTest {
    private fun conversation(
        id: String,
        updatedAt: Long,
        pinned: Boolean = false,
    ) = Conversation(id = id, title = id, updatedAt = updatedAt, pinned = pinned)

    private val now = 1_700_000_000_000L
    private val day = 24 * 60 * 60 * 1000L

    private fun bucketsOf(groups: List<Pair<ConversationSection, List<Conversation>>>) =
        groups.map { (section, _) -> section }

    @Test
    fun `pinned conversations lead in a group of their own`() {
        val groups =
            groupPinnedThenByDay(
                listOf(
                    conversation("pinned-old", now - 30 * day, pinned = true),
                    conversation("today", now),
                ),
                now = now,
            )

        assertEquals(ConversationSection.Pinned, groups.first().first)
        assertEquals(listOf("pinned-old"), groups.first().second.map { it.id })
        assertEquals(ConversationSection.Day(DayBucket.Today), groups[1].first)
        assertEquals(listOf("today"), groups[1].second.map { it.id })
    }

    @Test
    fun `no pinned group when nothing is pinned`() {
        val groups =
            groupPinnedThenByDay(
                listOf(conversation("today", now)),
                now = now,
            )

        assertEquals(listOf(ConversationSection.Day(DayBucket.Today)), bucketsOf(groups))
    }

    @Test
    fun `every conversation appears exactly once`() {
        val input =
            listOf(
                conversation("a", now, pinned = true),
                conversation("b", now),
                conversation("c", now - day),
                conversation("d", now - 40 * day, pinned = true),
            )

        val flattened = groupPinnedThenByDay(input, now).flatMap { it.second }

        assertEquals(input.size, flattened.size)
        assertEquals(input.map { it.id }.sorted(), flattened.map { it.id }.sorted())
    }

    @Test
    fun `days bucket into the four windows Apple uses`() {
        val groups =
            groupByDay(
                listOf(
                    conversation("today", now),
                    conversation("yesterday", now - day),
                    conversation("this-week", now - 3 * day),
                    conversation("this-month", now - 9 * day),
                ),
                now = now,
            )

        assertEquals(
            listOf(
                ConversationSection.Day(DayBucket.Today),
                ConversationSection.Day(DayBucket.Yesterday),
                ConversationSection.Day(DayBucket.PreviousSevenDays),
                ConversationSection.Day(DayBucket.PreviousThirtyDays),
            ),
            bucketsOf(groups),
        )
        assertEquals(listOf("this-month"), groups[3].second.map { it.id })
    }

    @Test
    fun `older conversations group by calendar month, newest first`() {
        val groups =
            groupByDay(
                listOf(
                    conversation("older", now - 200 * day),
                    conversation("old", now - 40 * day),
                    conversation("recent", now - day),
                ),
                now = now,
            )

        assertEquals(ConversationSection.Day(DayBucket.Yesterday), groups.first().first)
        assertEquals(3, groups.size)
        assertEquals(listOf("old"), groups[1].second.map { it.id })
        assertEquals(listOf("older"), groups[2].second.map { it.id })
        val months = bucketsOf(groups).drop(1).map { (it as ConversationSection.Day).bucket }
        assertTrue(months.all { it is DayBucket.Month })
        assertEquals(10, (months[0] as DayBucket.Month).month.toInt())
        assertEquals(4, (months[1] as DayBucket.Month).month.toInt())
    }

    @Test
    fun `sections are ordered even when the input is not`() {
        val groups =
            groupByDay(
                listOf(
                    conversation("old", now - 40 * day),
                    conversation("today", now),
                    conversation("week", now - 4 * day),
                    conversation("yesterday", now - day),
                ),
                now = now,
            )

        assertEquals(
            listOf(
                ConversationSection.Day(DayBucket.Today),
                ConversationSection.Day(DayBucket.Yesterday),
                ConversationSection.Day(DayBucket.PreviousSevenDays),
            ),
            bucketsOf(groups).take(3),
        )
    }
}
