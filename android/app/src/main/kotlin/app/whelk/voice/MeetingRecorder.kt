package app.whelk.voice

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.whelk_core.MeetingSegment
import uniffi.whelk_core.MeetingSide
import uniffi.whelk_core.renderMeeting

class MeetingRecorder(
    context: Context,
) {
    private val voice = VoiceTranscriber(context)
    private val segments = mutableListOf<MeetingSegment>()

    var isRecording by mutableStateOf(false)
        private set

    val problem: String?
        get() = (voice.state as? VoiceTranscriber.State.Unavailable)?.sentence

    fun start(): Boolean {
        if (isRecording) return true
        segments.clear()
        voice.onSegment = { text, atMs ->
            segments.add(MeetingSegment(side = MeetingSide.ME, text = text, atMs = atMs))
        }
        voice.start(VoiceTranscriber.Mode.CONTINUOUS) {
        }
        if (problem != null) return false
        isRecording = true
        return true
    }

    fun finish(): String {
        if (!isRecording) return renderMeeting(segments.toList())
        isRecording = false
        voice.finishContinuous()
        return renderMeeting(segments.toList())
    }

    fun release() {
        isRecording = false
        voice.release()
        segments.clear()
    }
}
