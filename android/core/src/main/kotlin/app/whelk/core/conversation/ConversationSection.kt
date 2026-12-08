package app.whelk.core.conversation

import app.whelk.core.storage.Conversation
import uniffi.whelk_core.DayBucket
import uniffi.whelk_core.dayBucket
import uniffi.whelk_core.dayBucketRank
import java.util.TimeZone

sealed interface ConversationSection {
    data object Pinned : ConversationSection

    data class Day(
        val bucket: DayBucket,
    ) : ConversationSection
}

fun groupPinnedThenByDay(
    conversations: List<Conversation>,
    now: Long = System.currentTimeMillis(),
): List<Pair<ConversationSection, List<Conversation>>> {
    val (pinned, rest) = conversations.partition { it.pinned }
    val groups =
        if (pinned.isEmpty()) {
            emptyList()
        } else {
            listOf(ConversationSection.Pinned to pinned)
        }
    return groups + groupByDay(rest, now)
}

fun groupByDay(
    conversations: List<Conversation>,
    now: Long = System.currentTimeMillis(),
): List<Pair<ConversationSection, List<Conversation>>> {
    val offsetSeconds = TimeZone.getDefault().getOffset(now) / 1000
    return conversations
        .groupBy { conversation ->
            dayBucket(conversation.updatedAt, now, offsetSeconds)
        }.toList()
        .sortedBy { (bucket, _) -> dayBucketRank(bucket) }
        .map { (bucket, items) -> ConversationSection.Day(bucket) as ConversationSection to items }
}
