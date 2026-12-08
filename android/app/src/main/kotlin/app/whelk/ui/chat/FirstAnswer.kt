package app.whelk.ui.chat

import app.whelk.core.event.Role
import app.whelk.core.event.StopReason
import app.whelk.core.event.TranscriptMessage
import app.whelk.core.event.WhelkJson
import kotlinx.serialization.json.jsonPrimitive
import uniffi.whelk_core.FirstAnswerCandidate
import uniffi.whelk_core.firstAnswerToRecord

internal object FirstAnswer {
    fun toRecord(
        recorded: String?,
        cloud: Boolean,
        answer: TranscriptMessage?,
    ): String? = firstAnswerToRecord(recorded, cloud, answer?.let(::candidate))

    fun shows(
        recorded: String?,
        message: TranscriptMessage,
    ): Boolean = recorded != null && recorded == message.id

    private fun candidate(answer: TranscriptMessage) =
        FirstAnswerCandidate(
            messageId = answer.id,
            role = WhelkJson.encodeToJsonElement(Role.serializer(), answer.role).jsonPrimitive.content,
            stopReason =
                answer.stopReason?.let {
                    WhelkJson.encodeToJsonElement(StopReason.serializer(), it).jsonPrimitive.content
                },
            failed = answer.error != null,
            text = answer.text,
        )
}
