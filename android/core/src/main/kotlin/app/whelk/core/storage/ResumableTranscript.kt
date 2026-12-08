package app.whelk.core.storage

import app.whelk.core.LogDecodeException
import app.whelk.core.event.SegmentAppend
import app.whelk.core.event.TranscriptState
import app.whelk.core.event.WhelkJson
import uniffi.whelk_core.TimedEvent
import uniffi.whelk_core.TranscriptFolder
import uniffi.whelk_record.EventCursor

data class CursoredEvent(
    val cursor: EventCursor,
    val timed: TimedEvent,
)

class ResumableTranscript {
    private var folder = TranscriptFolder()
    private var cursor: EventCursor? = null
    private var folded = 0
    private var held = TranscriptState()

    fun state(
        total: Int,
        after: (EventCursor?) -> List<CursoredEvent>,
    ): TranscriptState {
        var rows = after(cursor)
        if (rows.isEmpty() && total < folded) return held
        if (folded + rows.size != total) {
            restart()
            rows = after(null)
        }
        val patch = folder.apply(rows.map { it.timed })
        if (patch == null) {
            restart()
            throw LogDecodeException("whelk-core refused a batch of events")
        }
        val tail =
            runCatching { WhelkJson.decodeFromString(TranscriptState.serializer(), patch.stateJson) }
                .getOrElse {
                    restart()
                    throw LogDecodeException("TranscriptState failed to decode: ${it.message}")
                }
        val kept = held.messages.take(patch.keepMessages.toInt()).toMutableList()
        patch.appendJson?.let { json ->
            val append =
                runCatching { WhelkJson.decodeFromString(SegmentAppend.serializer(), json) }
                    .getOrNull()
                    ?.takeIf { it.message in kept.indices }
            if (append == null) {
                restart()
                throw LogDecodeException("SegmentAppend failed to decode")
            }
            kept[append.message] = append.applyTo(kept[append.message])
        }
        held = tail.copy(messages = kept + tail.messages)
        folded += rows.size
        cursor = rows.lastOrNull()?.cursor ?: cursor
        return held
    }

    private fun restart() {
        folder.close()
        folder = TranscriptFolder()
        cursor = null
        folded = 0
        held = TranscriptState()
    }
}
