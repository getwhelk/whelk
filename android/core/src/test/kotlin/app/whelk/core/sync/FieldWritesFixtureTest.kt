package app.whelk.core.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.whelk_core.decodeFieldWrite
import uniffi.whelk_core.encodeFieldWrite
import uniffi.whelk_core.syncFieldsConversation
import uniffi.whelk_core.syncFieldsMerge
import uniffi.whelk_core.syncFieldsState
import uniffi.whelk_core.syncedSettingKeys
import java.io.File

class FieldWritesFixtureTest {
    private val lines =
        File("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/field-writes.jsonl")
            .readLines()
            .filter { it.isNotEmpty() }

    @Test
    fun every_shared_field_write_round_trips_byte_for_byte() {
        assertEquals("the shared field-write fixture changed; update all three suites", 12, lines.size)
        lines.forEachIndexed { index, line ->
            val write = decodeFieldWrite(line.encodeToByteArray(), "device-a", (index + 1).toULong())!!
            assertEquals(line, encodeFieldWrite(write).decodeToString())
        }
    }

    @Test
    fun the_fixture_names_the_synced_settings_and_every_preset_field() {
        val writes = lines.map { decodeFieldWrite(it.encodeToByteArray(), "device-a", 1UL)!! }
        assertEquals("setting", writes[0].scope)
        assertEquals("appearance", writes[0].id)
        assertEquals("dark", writes[0].value)
        assertEquals(1_759_500_000_000L, writes[0].t)
        assertEquals("device-a", writes[0].device)
        assertEquals("Answer in short clauses.\nCite the record.", writes[1].value)
        assertEquals(syncedSettingKeys(), writes.filter { it.scope == "setting" }.map { it.id })
        assertEquals(
            listOf(
                "name",
                "system_prompt",
                "model_id",
                "connector_ids",
                "author",
                "created_at",
                "provenance",
                "removed",
            ),
            writes.filter { it.scope == "preset" }.map { it.field },
        )
        assertEquals("whelk.fields", syncFieldsConversation())

        val state = syncFieldsState(syncFieldsMerge("", writes.filter { it.field != "removed" })!!)
        val preset = state.presets.single()
        assertEquals("qwen3.8-27b-mlx", preset.modelId)
        assertEquals(listOf("github", "fetch"), preset.connectorIds)
        assertNull(preset.author)
        assertEquals(1_759_400_000_000L, preset.createdAt)
        assertEquals("hand_made", preset.origin)
        assertEquals(1_759_400_000L, preset.exportedAt)
    }
}
