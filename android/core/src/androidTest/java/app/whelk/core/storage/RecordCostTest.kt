package app.whelk.core.storage

import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import app.whelk.core.event.Channel
import app.whelk.core.event.MessageDelta
import app.whelk.core.event.SessionEvent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import java.io.File
import java.util.UUID

class RecordCostTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val name = "record-cost-${UUID.randomUUID()}.sqlite"
    private lateinit var record: WhelkRecord
    private lateinit var store: ConversationStore

    @Before
    fun setUp() {
        assumeTrue(
            "The speed measurements run only when asked for. See docs/qa.md.",
            InstrumentationRegistry.getArguments().getString("whelkSpeed") == "1",
        )
        val file = context.getDatabasePath(name)
        file.parentFile?.mkdirs()
        record = WhelkRecord.open(file.path, ByteArray(32) { it.toByte() }, ByteArray(32) { 7 })
        store = ConversationStore(record, ContextRecordStrings(context))
    }

    @After
    fun tearDown() {
        if (!::record.isInitialized) return
        record.close()
        val file = context.getDatabasePath(name)
        for (suffix in listOf("", "-wal", "-shm", "-journal")) File(file.path + suffix).delete()
    }

    private fun delta(index: Int): SessionEvent =
        SessionEvent.Delta(MessageDelta("m${index / 3}", Channel.TEXT, "tok "))

    private fun deltaPayload(index: Int) =
        """{"type":"message_delta","message_id":"m${index / 3}","channel":"text","text":"tok "}"""

    private suspend fun seeded(): String {
        val conversation = store.create(Conversation(title = "A long conversation"))
        store.importEvents(conversation.id, (0 until EVENTS).map { 1_700_000_000_000L + it to delta(it) })
        return conversation.id
    }

    private inline fun timed(work: () -> Unit): Long {
        val started = System.nanoTime()
        work()
        return System.nanoTime() - started
    }

    private fun report(
        case: String,
        samples: List<Long>,
        unitNanos: Long = 1_000,
        unit: String = "us",
    ) {
        val sorted = samples.sorted()

        fun at(fraction: Double) = sorted[maxOf(Math.ceil(sorted.size * fraction).toInt(), 1) - 1]
        Log.i(
            TAG,
            "$case: n=${sorted.size} p50 ${"%.1f".format(at(0.5).toDouble() / unitNanos)} $unit, " +
                "p90 ${"%.1f".format(at(0.9).toDouble() / unitNanos)} $unit",
        )
    }

    @Test
    fun appendCostAtTenThousandEvents() =
        runTest {
            val conversation = seeded()
            val samples =
                (0 until 200).map { index ->
                    timed { store.append(conversation, listOf(delta(EVENTS + index))) }
                }
            report("record: one append at 10k events", samples)
        }

    @Test
    fun batchAppendCostAtTenThousandEvents() =
        runTest {
            val conversation = seeded()
            val batch = (0 until 32).map(::delta)
            val samples = (0 until 50).map { timed { store.append(conversation, batch) } }
            report("record: a 32-event append at 10k events", samples)
        }

    private fun remote(index: Int) =
        RemoteEvent(
            "c1",
            "device-a",
            index.toLong(),
            1_700_000_000_000L + index,
            "message_delta",
            deltaPayload(index),
            "chain",
        )

    @Test
    fun pageApplyCostOfAFiveThousandEventCatchUp() =
        runTest {
            val oneByOne =
                (0 until CATCH_UP / PAGE).map { page ->
                    timed {
                        for (index in page * PAGE until (page + 1) * PAGE) {
                            store.applyRemoteEvents(
                                listOf(remote(index)),
                            )
                        }
                    }
                }
            val paged =
                (CATCH_UP / PAGE until 2 * CATCH_UP / PAGE).map { page ->
                    val events = (page * PAGE until (page + 1) * PAGE).map(::remote)
                    timed { store.applyRemoteEvents(events) }
                }
            assertEquals(2 * CATCH_UP, store.events("c1").size)
            report("sync: apply one 500-event page, one transaction per event", oneByOne, 1_000_000, "ms")
            report("sync: apply one 500-event page in one transaction", paged, 1_000_000, "ms")
        }

    private companion object {
        const val TAG = "whelk-speed"
        const val EVENTS = 10_000
        const val PAGE = 500
        const val CATCH_UP = 5_000
    }
}
