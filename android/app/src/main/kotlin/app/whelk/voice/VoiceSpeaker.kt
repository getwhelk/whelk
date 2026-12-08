package app.whelk.voice

import android.content.Context
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.whelk_core.speakableChunk
import uniffi.whelk_core.speakableTail
import java.util.Locale

class VoiceSpeaker(
    context: Context,
) {
    private var spokenPrefix: UInt = 0u

    var isSpeaking by mutableStateOf(false)
        private set

    @Volatile
    private var ready = false

    @Volatile
    private var usable = false

    private val engine =
        TextToSpeech(context.applicationContext) { status ->
            ready = status == TextToSpeech.SUCCESS
            if (ready) chooseVoice()
        }

    init {
        engine.setOnUtteranceProgressListener(
            object : UtteranceProgressListener() {
                override fun onStart(utteranceId: String?) {
                    isSpeaking = true
                }

                override fun onDone(utteranceId: String?) {
                    isSpeaking = engine.isSpeaking
                }

                @Deprecated("The signature the platform still calls.")
                override fun onError(utteranceId: String?) {
                    isSpeaking = engine.isSpeaking
                }
            },
        )
    }

    fun speakNewContent(text: String) {
        val chunk = speakableChunk(text, spokenPrefix) ?: return
        if (enqueue(chunk.text)) spokenPrefix = chunk.spokenPrefix
    }

    fun finish(text: String) {
        val tail = speakableTail(text, spokenPrefix) ?: return
        if (enqueue(tail.text)) spokenPrefix = tail.spokenPrefix
    }

    fun reset() {
        engine.stop()
        spokenPrefix = 0u
        isSpeaking = false
    }

    fun release() {
        engine.stop()
        engine.shutdown()
        isSpeaking = false
    }

    private fun enqueue(sentence: String): Boolean {
        if (!ready || !usable) return false
        isSpeaking = true
        engine.speak(sentence, TextToSpeech.QUEUE_ADD, null, sentence.hashCode().toString())
        return true
    }

    private fun chooseVoice() {
        val wanted = Locale.getDefault()
        val local = engine.voices.orEmpty().filterNot { it.isNetworkConnectionRequired }
        if (local.isEmpty()) {
            usable = false
            return
        }
        val sameRegion = local.filter { it.locale == wanted }
        val candidates =
            sameRegion.ifEmpty {
                local.filter { it.locale.language == wanted.language }
            }
        val best = candidates.maxByOrNull { rank(it) }
        usable = best != null
        best?.let { engine.voice = it }
    }

    private fun rank(voice: Voice): Int = voice.quality
}
