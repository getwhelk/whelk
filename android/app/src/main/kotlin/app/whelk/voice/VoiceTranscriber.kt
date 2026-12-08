package app.whelk.voice

import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.whelk.R

class VoiceTranscriber(
    private val context: Context,
) {
    enum class Mode {
        DICTATION,
        CONTINUOUS,
    }

    sealed interface State {
        data object Idle : State

        data object Listening : State

        data class Unavailable(
            val sentence: String,
        ) : State
    }

    var state: State by mutableStateOf(State.Idle)
        private set

    val isListening: Boolean get() = state is State.Listening

    private var recognizer: SpeechRecognizer? = null
    private var onFinal: ((String) -> Unit)? = null
    private var mode = Mode.DICTATION

    private var finishing = false

    var onSegment: ((String, Long) -> Unit)? = null

    private var consecutiveErrors = 0

    fun start(
        mode: Mode = Mode.DICTATION,
        onFinal: (String) -> Unit,
    ) {
        if (isListening) return
        this.mode = mode
        consecutiveErrors = 0
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S ||
            !SpeechRecognizer.isOnDeviceRecognitionAvailable(context)
        ) {
            state = State.Unavailable(context.getString(R.string.voice_no_on_device_model))
            return
        }
        this.onFinal = onFinal
        val speech = SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
        recognizer = speech
        speech.setRecognitionListener(listener)
        speech.startListening(listenIntent())
        state = State.Listening
    }

    private fun listenIntent() =
        Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(
                RecognizerIntent.EXTRA_LANGUAGE_MODEL,
                RecognizerIntent.LANGUAGE_MODEL_FREE_FORM,
            )
            putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
        }

    fun finishContinuous() {
        if (recognizer == null) return
        finishing = true
        recognizer?.stopListening()
    }

    fun stop() {
        recognizer?.stopListening()
    }

    fun release() {
        finishing = false
        recognizer?.destroy()
        recognizer = null
        state = State.Idle
    }

    private val listener =
        object : RecognitionListener {
            override fun onReadyForSpeech(params: Bundle?) = Unit

            override fun onBeginningOfSpeech() = Unit

            override fun onRmsChanged(rmsdB: Float) = Unit

            override fun onBufferReceived(buffer: ByteArray?) = Unit

            override fun onEndOfSpeech() = Unit

            override fun onResults(results: Bundle?) {
                val heard = deliver(results)
                if (finishing) {
                    finishing = false
                    state = State.Idle
                    release()
                    return
                }
                if (mode == Mode.CONTINUOUS) {
                    if (heard) {
                        consecutiveErrors = 0
                    } else {
                        consecutiveErrors += 1
                        if (consecutiveErrors >= MAX_CONSECUTIVE_ERRORS) {
                            state = State.Idle
                            release()
                            return
                        }
                    }
                    rearm()
                } else {
                    finish()
                }
            }

            override fun onPartialResults(partialResults: Bundle?) = Unit

            override fun onEvent(
                eventType: Int,
                params: Bundle?,
            ) = Unit

            override fun onError(error: Int) {
                if (finishing) {
                    finishing = false
                    state = State.Idle
                    release()
                    return
                }
                if (mode == Mode.CONTINUOUS && recoverable(error)) {
                    consecutiveErrors += 1
                    if (consecutiveErrors < MAX_CONSECUTIVE_ERRORS) {
                        rearm()
                        return
                    }
                }
                val next =
                    when (error) {
                        SpeechRecognizer.ERROR_NO_MATCH,
                        SpeechRecognizer.ERROR_SPEECH_TIMEOUT,
                        SpeechRecognizer.ERROR_CLIENT,
                        -> State.Idle

                        SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS ->
                            State.Unavailable(context.getString(R.string.voice_no_microphone))

                        else ->
                            State.Unavailable(context.getString(R.string.voice_failed))
                    }
                release()
                state = next
            }
        }

    private fun deliver(results: Bundle?): Boolean {
        val heard =
            results
                ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                ?.firstOrNull()
                ?.trim()
                .orEmpty()
        if (heard.isEmpty()) return false
        when (mode) {
            Mode.DICTATION -> onFinal?.invoke(heard)
            Mode.CONTINUOUS -> onSegment?.invoke(heard, System.currentTimeMillis())
        }
        return true
    }

    private fun rearm() {
        val speech = recognizer ?: return
        speech.startListening(listenIntent())
        state = State.Listening
    }

    private fun recoverable(error: Int): Boolean =
        error == SpeechRecognizer.ERROR_NO_MATCH ||
            error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT ||
            error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY

    private fun finish() {
        state = State.Idle
        release()
    }

    private companion object {
        const val MAX_CONSECUTIVE_ERRORS = 3
    }
}
