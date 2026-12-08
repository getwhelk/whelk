package app.whelk.core.sync

import app.whelk.core.TimedSessionEvent
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.WhelkJson
import app.whelk.core.foldEvents
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.whelk_core.MergeEntry
import uniffi.whelk_core.mergeLog
import uniffi.whelk_core.mergeOrderSql
import java.io.File

class MergedOrderFixtureTest {
    private val fixture =
        Json
            .parseToJsonElement(
                File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/merged-order.json").readText(),
            ).jsonObject

    private fun string(
        row: JsonObject,
        key: String,
    ) = row.getValue(key).jsonPrimitive.content

    private val rows =
        fixture.getValue("rows").jsonArray.map { element ->
            val row = element.jsonObject
            MergeEntry(
                device = string(row, "device"),
                seq =
                    row
                        .getValue("seq")
                        .jsonPrimitive.long
                        .toULong(),
                timestamp = row.getValue("timestamp").jsonPrimitive.long,
                eventJson = string(row, "event"),
            )
        }

    private val merged =
        fixture.getValue("merged").jsonArray.map { element ->
            val key = element.jsonObject
            string(key, "device") to
                key
                    .getValue("seq")
                    .jsonPrimitive.long
                    .toULong()
        }

    @Test
    fun the_fixture_holds_twelve_rows_from_two_devices() {
        assertEquals("the merged-order fixture changed; update all three suites", 12, rows.size)
        assertEquals(2, rows.map { it.device }.toSet().size)
    }

    @Test
    fun merge_log_reads_the_shared_order_whatever_the_arrival_order() {
        assertEquals(merged, mergeLog(rows).map { it.device to it.seq })
        assertEquals(merged, mergeLog(rows.reversed()).map { it.device to it.seq })
    }

    @Test
    fun the_store_orders_by_the_merge_keys_from_the_core() {
        assertEquals("seq, device", mergeOrderSql())
    }

    @Test
    fun the_merged_log_folds_to_the_fixture_messages() {
        val state =
            foldEvents(
                mergeLog(rows).map {
                    TimedSessionEvent(it.timestamp, WhelkJson.decodeFromString(SessionEvent.serializer(), it.eventJson))
                },
            )
        assertEquals(
            fixture.getValue("messages").jsonArray.map { it.jsonPrimitive.content },
            state.messages.map { it.id },
        )
    }
}
