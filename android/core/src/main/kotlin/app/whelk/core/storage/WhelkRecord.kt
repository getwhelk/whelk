package app.whelk.core.storage

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import uniffi.whelk_record.Record
import uniffi.whelk_record.RecordChange
import uniffi.whelk_record.RecordException
import uniffi.whelk_record.RecordObserver
import uniffi.whelk_record.RecordOrigin
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

class WhelkRecord private constructor(
    internal val store: Record,
) : AutoCloseable {
    private val changes = RecordChanges()

    init {
        store.setObserver(changes)
    }

    internal fun <T> observe(
        matches: (RecordChange) -> Boolean,
        read: suspend () -> T,
    ): Flow<T> =
        flow {
            val wake = Channel<Unit>(Channel.CONFLATED)
            val watch = changes.watch(matches) { wake.trySend(Unit) }
            try {
                wake.send(Unit)
                for (signal in wake) emit(read())
            } finally {
                changes.stop(watch)
            }
        }.conflate().flowOn(Dispatchers.IO)

    override fun close() {
        store.setObserver(null)
        store.close()
    }

    companion object {
        const val FILE_NAME = "whelk.sqlite"

        fun open(context: Context): WhelkRecord {
            val file = file(context)
            file.parentFile?.mkdirs()
            val key = DatabaseKey.loadOrCreate(context)
            return try {
                open(file.path, key, DeviceKey.loadOrCreate(context))
            } finally {
                key.fill(0)
            }
        }

        fun open(
            path: String,
            key: ByteArray,
            deviceSeed: ByteArray?,
        ): WhelkRecord =
            try {
                WhelkRecord(Record.open(path, key, RecordOrigin.ANDROID, deviceSeed))
            } catch (refusal: RecordException) {
                throw RecordOpenFailure.of(refusal)
            }

        fun inMemory(deviceSeed: ByteArray? = null): WhelkRecord = WhelkRecord(Record.inMemory(deviceSeed))

        fun file(context: Context): File = context.getDatabasePath(FILE_NAME)

        fun discard(context: Context) {
            val file = file(context)
            for (suffix in listOf("", "-wal", "-shm", "-journal")) {
                File(file.path + suffix).delete()
            }
            DatabaseKey.discard(context)
        }
    }
}

class RecordOpenFailure(
    val reason: Reason,
    detail: String,
    cause: Throwable? = null,
) : Exception(detail, cause) {
    enum class Reason {
        KEY_REJECTED,
        NEWER_THAN_THIS_BUILD,
        NO_SPACE,
        ADOPTION_REFUSED,
        FAILED,
    }

    val offersNewRecord: Boolean get() = reason == Reason.KEY_REJECTED

    companion object {
        fun of(refusal: RecordException): RecordOpenFailure =
            RecordOpenFailure(
                reason =
                    when (refusal) {
                        is RecordException.KeyRejected -> Reason.KEY_REJECTED
                        is RecordException.NewerThanThisBuild -> Reason.NEWER_THAN_THIS_BUILD
                        is RecordException.NoSpace -> Reason.NO_SPACE
                        is RecordException.AdoptionRefused -> Reason.ADOPTION_REFUSED
                        is RecordException.Sqlite -> Reason.FAILED
                    },
                detail = refusal.toString(),
                cause = refusal,
            )
    }
}

private class RecordChanges : RecordObserver {
    private class Watch(
        val matches: (RecordChange) -> Boolean,
        val wake: () -> Unit,
    )

    private val next = AtomicLong()
    private val watches = ConcurrentHashMap<Long, Watch>()

    override fun changed(change: RecordChange) {
        for (watch in watches.values) {
            if (watch.matches(change)) watch.wake()
        }
    }

    fun watch(
        matches: (RecordChange) -> Boolean,
        wake: () -> Unit,
    ): Long {
        val id = next.incrementAndGet()
        watches[id] = Watch(matches, wake)
        return id
    }

    fun stop(id: Long) {
        watches.remove(id)
    }
}

internal fun RecordChange.touches(
    table: String,
    conversationId: String? = null,
): Boolean =
    table in tables &&
        (conversationId == null || conversationIds.isEmpty() || conversationId in conversationIds)
