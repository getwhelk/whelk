package app.whelk.core.storage

import uniffi.whelk_core.ProvenanceStatus

sealed interface PresetProvenanceNote {
    data object Silent : PresetProvenanceNote

    data object Unrecorded : PresetProvenanceNote

    data object Altered : PresetProvenanceNote

    data object FromTeam : PresetProvenanceNote

    data object FromFile : PresetProvenanceNote

    data class Signed(
        val by: String,
    ) : PresetProvenanceNote

    data object SignatureRejected : PresetProvenanceNote

    val isFailure: Boolean get() = this is Altered || this is SignatureRejected
}

fun presetProvenanceNote(
    status: ProvenanceStatus,
    origin: String?,
): PresetProvenanceNote =
    when (status) {
        is ProvenanceStatus.Unrecorded ->
            if (origin == null || origin == PresetArrival.HAND_MADE) {
                PresetProvenanceNote.Silent
            } else {
                PresetProvenanceNote.Unrecorded
            }
        is ProvenanceStatus.Altered -> PresetProvenanceNote.Altered
        is ProvenanceStatus.Intact ->
            when (origin) {
                PresetArrival.TEAM -> PresetProvenanceNote.FromTeam
                PresetArrival.URL -> PresetProvenanceNote.FromFile
                else -> PresetProvenanceNote.Silent
            }
        is ProvenanceStatus.Signed -> PresetProvenanceNote.Signed(status.by)
        is ProvenanceStatus.SignatureRejected -> PresetProvenanceNote.SignatureRejected
    }

object PresetArrival {
    const val TEAM = "team"
    const val URL = "url"
    const val HAND_MADE = "hand_made"
}
