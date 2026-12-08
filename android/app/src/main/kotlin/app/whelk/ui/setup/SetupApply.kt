package app.whelk.ui.setup

import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind

object SetupApply {
    data class PlannedRow(
        val row: ServerConfig,
        val apiKey: String?,
        val wantsWake: Boolean,
    )

    fun rows(
        state: SetupState,
        name: (Int) -> String = { it.toString() },
    ): List<PlannedRow> =
        state.writtenServers.map { written ->
            PlannedRow(
                row =
                    ServerConfig(
                        name = name(written.name),
                        baseUrl = written.baseUrl,
                        kind = written.kind,
                        dialect = written.dialect,
                        workspace = written.workspace,
                        defaultModel = state.defaultModelId.takeIf { written.kind == ServerKind.WHELK_DAEMON },
                    ),
                apiKey = written.apiKey,
                wantsWake = written.kind == ServerKind.WHELK_DAEMON,
            )
        }
}
