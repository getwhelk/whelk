package app.whelk.core.storage

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.ProvenanceStatus

class PresetProvenanceNoteTest {
    @Test
    fun aLocallyMadePresetSaysNothing() {
        assertEquals(
            PresetProvenanceNote.Silent,
            presetProvenanceNote(ProvenanceStatus.Unrecorded, null),
        )
        assertEquals(
            PresetProvenanceNote.Silent,
            presetProvenanceNote(ProvenanceStatus.Unrecorded, PresetArrival.HAND_MADE),
        )
        assertEquals(
            PresetProvenanceNote.Silent,
            presetProvenanceNote(ProvenanceStatus.Intact, PresetArrival.HAND_MADE),
        )
    }

    @Test
    fun aPresetThatArrivedWithNothingToCheckSaysSo() {
        assertEquals(
            PresetProvenanceNote.Unrecorded,
            presetProvenanceNote(ProvenanceStatus.Unrecorded, PresetArrival.URL),
        )
        assertEquals(
            PresetProvenanceNote.Unrecorded,
            presetProvenanceNote(ProvenanceStatus.Unrecorded, PresetArrival.TEAM),
        )
    }

    @Test
    fun anIntactPresetSaysWhereItCameFrom() {
        assertEquals(
            PresetProvenanceNote.FromTeam,
            presetProvenanceNote(ProvenanceStatus.Intact, PresetArrival.TEAM),
        )
        assertEquals(
            PresetProvenanceNote.FromFile,
            presetProvenanceNote(ProvenanceStatus.Intact, PresetArrival.URL),
        )
    }

    @Test
    fun anUnknownOriginFromALaterBuildIsSilentRatherThanMisreported() {
        assertEquals(
            PresetProvenanceNote.Silent,
            presetProvenanceNote(ProvenanceStatus.Intact, "marketplace"),
        )
    }

    @Test
    fun theTwoFailuresAreReportedWhateverTheOrigin() {
        for (origin in listOf(null, PresetArrival.HAND_MADE, PresetArrival.URL, PresetArrival.TEAM)) {
            assertEquals(
                PresetProvenanceNote.Altered,
                presetProvenanceNote(ProvenanceStatus.Altered, origin),
            )
            assertEquals(
                PresetProvenanceNote.SignatureRejected,
                presetProvenanceNote(ProvenanceStatus.SignatureRejected, origin),
            )
        }
    }

    @Test
    fun aSignedPresetCarriesTheNameTheKeyAttested() {
        val note = presetProvenanceNote(ProvenanceStatus.Signed("Acme"), PresetArrival.TEAM)
        assertEquals(PresetProvenanceNote.Signed("Acme"), note)
        assertEquals("Acme", (note as PresetProvenanceNote.Signed).by)
    }

    @Test
    fun onlyTheTwoFailuresAreFailures() {
        assertTrue(PresetProvenanceNote.Altered.isFailure)
        assertTrue(PresetProvenanceNote.SignatureRejected.isFailure)
        assertFalse(PresetProvenanceNote.Silent.isFailure)
        assertFalse(PresetProvenanceNote.Unrecorded.isFailure)
        assertFalse(PresetProvenanceNote.FromTeam.isFailure)
        assertFalse(PresetProvenanceNote.FromFile.isFailure)
        assertFalse(PresetProvenanceNote.Signed("Acme").isFailure)
    }
}
