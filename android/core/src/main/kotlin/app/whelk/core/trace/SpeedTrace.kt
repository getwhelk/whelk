package app.whelk.core.trace

import android.os.Build
import android.os.Trace
import java.util.concurrent.atomic.AtomicInteger

object SpeedTrace {
    const val OPEN_RECORD = "whelk.open-record"
    const val OPEN_CONVERSATION = "whelk.open-conversation"
    const val FLUSH_TO_FRAME = "whelk.flush-to-frame"
    const val FOLD_FLUSH = "whelk.fold-flush"
    const val MARKDOWN_PARSE = "whelk.markdown-parse"

    private val cookies = AtomicInteger()

    inline fun <T> section(
        name: String,
        block: () -> T,
    ): T {
        Trace.beginSection(name)
        try {
            return block()
        } finally {
            Trace.endSection()
        }
    }

    fun begin(name: String): Int {
        val cookie = cookies.incrementAndGet()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) Trace.beginAsyncSection(name, cookie)
        return cookie
    }

    fun end(
        name: String,
        cookie: Int,
    ) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) Trace.endAsyncSection(name, cookie)
    }
}
