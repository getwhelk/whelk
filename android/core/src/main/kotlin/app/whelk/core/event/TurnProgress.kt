package app.whelk.core.event

import kotlin.math.roundToInt

data class TurnProgress(
    val elapsedMs: Long,
    val timeToFirstTokenMs: Long?,
    val outputTokens: UInt?,
    val tokensPerSecond: Double?,
    val finished: Boolean,
)

fun TranscriptMessage.turnProgress(nowMs: Long): TurnProgress? {
    if (role != Role.ASSISTANT) return null
    val started = startedAtMs ?: return null
    val finished = !isStreaming
    val end = endedAtMs ?: nowMs
    val elapsed = (end - started).coerceAtLeast(0)
    val timeToFirstToken = firstDeltaAtMs?.let { (it - started).coerceAtLeast(0) }
    val finalTokens = usage?.completionTokens?.takeIf { it > 0 }?.toUInt()
    val tokens = if (finished) finalTokens ?: outputTokens else outputTokens
    val perSecond =
        firstDeltaAtMs?.let { first ->
            tokens?.takeIf { it > 0u }?.let { count ->
                val seconds = (end - first).coerceAtLeast(0) / 1000.0
                if (seconds > 0.0) count.toLong() / seconds else null
            }
        }
    return TurnProgress(elapsed, timeToFirstToken, tokens, perSecond, finished)
}

fun TranscriptMessage.progressLabel(nowMs: Long): String? {
    val progress = turnProgress(nowMs) ?: return null
    if (progress.finished &&
        (error != null || stopReason == StopReason.ERROR || stopReason == StopReason.CANCELLED)
    ) {
        return "Stopped"
    }

    fun rate(tokens: UInt): String {
        val perSecond = progress.tokensPerSecond
        return if (perSecond != null && perSecond > 0.0) {
            "$tokens tok · ${perSecond.roundToInt()} tok/s"
        } else {
            "$tokens tok"
        }
    }
    val seconds = "%.1fs".format(progress.elapsedMs / 1000.0)
    return when {
        progress.timeToFirstTokenMs == null && !progress.finished -> seconds
        progress.outputTokens != null -> rate(progress.outputTokens)
        !progress.finished -> seconds
        else -> null
    }
}
