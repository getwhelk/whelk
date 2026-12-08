package app.whelk.core.adapter

import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import uniffi.whelk_core.ChatResume
import uniffi.whelk_core.ResumeDecision
import java.io.IOException
import java.io.InputStream

class ChatAnswerReader(
    private val turn: String?,
    private val reopen: (String) -> InputStream?,
    private val onReconnecting: (Int) -> Unit,
    private val sleep: suspend (Long) -> Unit = { delay(it) },
) {
    sealed interface Ending {
        data object Read : Ending

        data object Gone : Ending

        data class Failed(
            val cause: IOException,
        ) : Ending
    }

    suspend fun read(
        first: InputStream,
        complete: () -> Boolean,
        push: suspend (ByteArray, Int) -> Unit,
    ): Ending {
        val cursor = turn?.let(::ChatResume)
        try {
            var stream = first
            val chunk = ByteArray(BUFFER)
            while (true) {
                var failure: IOException? = null
                try {
                    while (true) {
                        currentCoroutineContext().ensureActive()
                        val read = stream.read(chunk)
                        if (read < 0) break
                        cursor?.received(read.toULong())
                        push(chunk, read)
                    }
                } catch (dropped: IOException) {
                    failure = dropped
                }
                if (failure == null && complete()) return Ending.Read
                if (cursor == null) return failure?.let(Ending::Failed) ?: Ending.Read
                stream = reconnect(cursor, failure == null, failure) ?: return Ending.Gone
            }
        } catch (gaveUp: GaveUp) {
            return gaveUp.failure?.let(Ending::Failed) ?: Ending.Read
        } finally {
            cursor?.close()
        }
    }

    private class GaveUp(
        val failure: IOException?,
    ) : Exception()

    private suspend fun reconnect(
        cursor: ChatResume,
        endedCleanly: Boolean,
        failure: IOException?,
    ): InputStream? {
        var clean = endedCleanly
        var last = failure
        while (true) {
            val decision = cursor.dropped(clean)
            if (decision !is ResumeDecision.Reconnect) throw GaveUp(last)
            onReconnecting(decision.attempt.toInt())
            sleep(decision.afterMillis.toLong())
            try {
                return reopen(decision.path)
            } catch (again: IOException) {
                last = again
                clean = false
            }
        }
    }

    private companion object {
        const val BUFFER = 8192
    }
}
