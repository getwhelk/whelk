package app.whelk.core.storage

data class RosterApplyResult(
    val added: Int,
    val unreachable: List<String> = emptyList(),
    val unsupported: List<String> = emptyList(),
    val presetsInstalled: Int = 0,
    val presetsRefused: Int = 0,
) {
    val hasGaps: Boolean get() =
        unreachable.isNotEmpty() ||
            unsupported.isNotEmpty()
}

data class RosterCode(
    val url: String? = null,
    val problem: uniffi.whelk_core.PairingProblem? = null,
)
