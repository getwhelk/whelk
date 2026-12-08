package app.whelk.core.storage

import app.whelk.core.preset.PresetSignatureVerifier
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.whelk_core.PresetOrigin
import uniffi.whelk_core.ProvenanceStatus
import uniffi.whelk_core.SharedPreset
import uniffi.whelk_core.checkPresetProvenance
import uniffi.whelk_core.decodePreset
import uniffi.whelk_core.presetFingerprint
import uniffi.whelk_core.presetOriginWire

class PresetStoreTest {
    private lateinit var record: WhelkRecord
    private lateinit var store: PresetStore

    @Before
    fun setUp() {
        record = WhelkRecord.inMemory(testSeed)
        store = PresetStore(record)
    }

    @After
    fun tearDown() = record.close()

    private fun sample(name: String = "Reviewer") =
        Preset(
            name = name,
            systemPrompt = "Be terse.",
            serverId = "server-1",
            modelId = "qwen3-30b",
            connectorIds = listOf("github", "notion"),
            author = "Duncan",
        )

    private suspend fun stampedSample(): SharedPreset {
        val text = store.exportText(sample())
        return decodePreset(text).preset ?: error("refused")
    }

    @Test
    fun aPresetRoundTripsThroughStorage() =
        runTest {
            val preset = sample()
            store.save(preset)

            val back = store.preset(preset.id) ?: error("not stored")
            assertEquals(preset.name, back.name)
            assertEquals(preset.systemPrompt, back.systemPrompt)
            assertEquals(preset.serverId, back.serverId)
            assertEquals(preset.modelId, back.modelId)
            assertEquals(preset.author, back.author)
            assertEquals(listOf("github", "notion"), back.connectorIds)
        }

    @Test
    fun aConnectorIdWithAQuoteSurvives() =
        runTest {
            val preset = sample().copy(connectorIds = listOf("odd\"name", "plain"))
            store.save(preset)
            assertEquals(listOf("odd\"name", "plain"), store.preset(preset.id)!!.connectorIds)
        }

    @Test
    fun aConnectorIdWithABackslashSurvives() =
        runTest {
            val preset = sample().copy(connectorIds = listOf("odd\\", "plain"))
            store.save(preset)
            assertEquals(listOf("odd\\", "plain"), store.preset(preset.id)!!.connectorIds)
        }

    @Test
    fun presetsListNewestFirstAndDeleteRemovesExactlyOne() =
        runTest {
            val older = sample("Older").copy(createdAt = 1_000)
            val newer = sample("Newer").copy(createdAt = 2_000)
            store.save(older)
            store.save(newer)

            assertEquals(listOf("Newer", "Older"), store.presets().map { it.name })

            store.delete(older.id)
            assertEquals(listOf("Newer"), store.presets().map { it.name })
        }

    @Test
    fun anExportedPresetCarriesNoLocalIdentifiers() =
        runTest {
            val preset = sample()
            val text = store.exportText(preset)

            assertTrue("the preset id escaped", !text.contains(preset.id))
            assertTrue("the server id escaped", !text.contains("server-1"))
            assertTrue(text.contains("qwen3-30b"))
        }

    @Test
    fun anImportedPresetKeepsWhatTravelsAndDropsWhatDoesNot() =
        runTest {
            val imported = store.import(store.exportText(sample()), PresetOrigin.URL).preset ?: error("refused")

            assertEquals("Reviewer", imported.name)
            assertEquals(listOf("github", "notion"), imported.connectorIds)
            assertEquals("qwen3-30b", imported.modelId)
            assertEquals("Duncan", imported.author)
            assertNull(imported.serverId)
        }

    @Test
    fun aFileWithTheStampFaultIsRepairedOnTheWayIn() =
        runTest {
            val sound = stampedSample()
            val damaged = sound.copy(exportedAt = sound.exportedAt + 1)
            assertEquals(
                "the fixture must carry the fault before it is imported",
                ProvenanceStatus.Altered,
                checkPresetProvenance(damaged, ByteArray(0), PresetSignatureVerifier),
            )

            val imported = store.importShared(damaged, PresetOrigin.URL)

            assertEquals(sound.exportedAt, imported.exportedAt)
            assertEquals(
                "a repaired import must read as intact, or the repair achieved nothing",
                ProvenanceStatus.Intact,
                checkPresetProvenance(imported.shared(), ByteArray(0), PresetSignatureVerifier),
            )
        }

    @Test
    fun aSoundFileIsImportedVerbatim() =
        runTest {
            val sound = stampedSample()
            val imported = store.importShared(sound, PresetOrigin.URL)
            assertEquals(sound.exportedAt, imported.exportedAt)
            assertEquals(sound.fingerprint, imported.fingerprint)
        }

    @Test
    fun importingTwiceMakesTwoPresets() =
        runTest {
            val text = store.exportText(sample())
            val first = store.import(text, PresetOrigin.URL).preset ?: error("refused")
            val second = store.import(text, PresetOrigin.URL).preset ?: error("refused")

            assertNotEquals(first.id, second.id)
            assertEquals(2, store.presets().size)
        }

    @Test
    fun junkIsRefusedWithAReasonRatherThanStored() =
        runTest {
            val result = store.import("not a preset", PresetOrigin.URL)
            assertNull(result.preset)
            assertTrue(result.problem != null)
            assertTrue(store.presets().isEmpty())
        }

    @Test
    fun theStoredOriginSpellingsAreTheCoresOwn() {
        assertEquals(PresetArrival.TEAM, presetOriginWire(PresetOrigin.TEAM))
        assertEquals(PresetArrival.URL, presetOriginWire(PresetOrigin.URL))
        assertEquals(PresetArrival.HAND_MADE, presetOriginWire(PresetOrigin.HAND_MADE))
    }

    @Test
    fun theImporterRecordsArrivalRatherThanTheFilesClaim() =
        runTest {
            val text = store.exportText(sample())
            assertTrue("the file should claim hand_made", text.contains("hand_made"))

            val asFile = store.import(text, PresetOrigin.URL).preset ?: error("refused")
            assertEquals(PresetArrival.URL, asFile.origin)

            val asTeam = store.import(text, PresetOrigin.TEAM).preset ?: error("refused")
            assertEquals(PresetArrival.TEAM, asTeam.origin)
        }

    @Test
    fun forwardingKeepsTheAuthorsAttestation() =
        runTest {
            val original = store.exportText(sample())
            val imported = store.import(original, PresetOrigin.URL).preset ?: error("refused")
            val forwarded = store.exportText(imported)

            val before = decodePreset(original).preset ?: error("the core refused it")
            val after = decodePreset(forwarded).preset ?: error("the core refused the forward")

            assertEquals(before.name, after.name)
            assertEquals(before.systemPrompt, after.systemPrompt)
            assertEquals(before.modelId, after.modelId)
            assertEquals(before.connectorIds, after.connectorIds)
            assertEquals(before.author, after.author)
            assertEquals(before.exportedAt, after.exportedAt)
            assertEquals(before.fingerprint, after.fingerprint)
            assertEquals(before.signedBy, after.signedBy)
            assertEquals(before.signature, after.signature)

            assertEquals(after.fingerprint, presetFingerprint(after))

            assertEquals(PresetArrival.HAND_MADE, before.origin)
            assertEquals(PresetArrival.URL, after.origin)
        }

    @Test
    fun anEditedPresetKeepsTheFingerprintItNoLongerMatches() =
        runTest {
            val imported =
                store.import(store.exportText(sample()), PresetOrigin.URL).preset
                    ?: error("refused")
            store.save(imported.copy(systemPrompt = "Be effusive."))

            val loaded = store.preset(imported.id) ?: error("gone")
            assertEquals(imported.fingerprint, loaded.fingerprint)
            assertEquals("Be effusive.", loaded.systemPrompt)
        }

    @Test
    fun aFileWithNoFingerprintIsUnrecordedRatherThanIntact() =
        runTest {
            val bare =
                """{"version":1,"name":"Reviewer","system_prompt":"Be terse.","exported_at":1700000000}"""
            val imported = store.import(bare, PresetOrigin.URL).preset ?: error("refused")
            assertNull("nothing should have stamped it", imported.fingerprint)

            val status =
                checkPresetProvenance(imported.shared(), ByteArray(0), PresetSignatureVerifier)
            assertEquals(ProvenanceStatus.Unrecorded, status)
            assertEquals(
                PresetProvenanceNote.Unrecorded,
                presetProvenanceNote(status, imported.origin),
            )
        }

    @Test
    fun exportStillStampsAPresetWrittenHere() =
        runTest {
            val text = store.exportText(sample())
            val written = decodePreset(text).preset ?: error("the core refused it")
            assertTrue("export must stamp", written.fingerprint != null)
            assertEquals(PresetArrival.HAND_MADE, written.origin)
        }

    @Test
    fun forwardingAFingerprintlessArrivalDoesNotStampIt() =
        runTest {
            val bare =
                """{"version":1,"name":"Reviewer","system_prompt":"Alice wrote this."}"""
            val imported = store.import(bare, PresetOrigin.URL).preset ?: error("refused")
            store.save(imported.copy(systemPrompt = "Bob edited it."))
            val edited = store.preset(imported.id) ?: error("gone")

            val forwarded = decodePreset(store.exportText(edited)).preset ?: error("refused")

            assertNull("a forwarded arrival must not be stamped", forwarded.fingerprint)
            assertEquals(PresetArrival.URL, forwarded.origin)
            val after = store.preset(imported.id) ?: error("gone")
            assertNull(after.fingerprint)
        }

    @Test
    fun exportingTwiceWritesTheSameFingerprint() =
        runTest {
            val preset = sample()
            store.save(preset)

            val first = store.exportText(preset)
            val second = store.exportText(store.preset(preset.id) ?: error("gone"))
            assertEquals(first, second)

            val stored = store.preset(preset.id) ?: error("gone")
            assertEquals(PresetArrival.HAND_MADE, stored.origin)
            assertTrue("the stamp must be stored", stored.fingerprint != null)
            assertTrue("the export time must be stored", stored.exportedAt != null)
        }

    @Test
    fun provenanceSurvivesTheDatabase() =
        runTest {
            val imported =
                store.import(store.exportText(sample()), PresetOrigin.URL).preset
                    ?: error("refused")

            val loaded = store.preset(imported.id) ?: error("gone")
            assertEquals(PresetArrival.URL, loaded.origin)
            assertEquals(imported.fingerprint, loaded.fingerprint)
            assertEquals(imported.exportedAt, loaded.exportedAt)
            assertTrue("a stamped file must carry a fingerprint", loaded.fingerprint != null)
        }
}
