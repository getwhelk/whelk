package app.whelk.seat

import app.whelk.core.adapter.AdapterError
import app.whelk.core.adapter.AdapterException
import app.whelk.core.adapter.SeatClient
import app.whelk.core.storage.SecretStore
import app.whelk.core.storage.ServerConfig
import app.whelk.settings.WhelkSettings

sealed interface JoinOutcome {
    data object Success : JoinOutcome

    data object Refused : JoinOutcome

    data object Failed : JoinOutcome
}

fun refusedByServer(cause: Throwable): Boolean {
    val error = (cause as? AdapterException)?.error as? AdapterError.Http
    return error != null && error.status in 400..499
}

class SeatEnrollment(
    private val seatClient: SeatClient,
    private val secrets: SecretStore,
    private val settings: WhelkSettings,
) {
    suspend fun join(
        server: ServerConfig,
        code: String,
        holder: String,
    ): JoinOutcome =
        runCatching {
            val lease = seatClient.accept(server, code.trim(), holder.trim())
            val deviceKey = seatClient.deviceKey(server, bearer = lease)
            secrets.setSeatLeaseToken(lease)
            secrets.setSeatDeviceKey(deviceKey)
            secrets.setOrgLicenseToken(null)
            settings.seatHolder = holder
            settings.seatServerId = server.id
            settings.bumpSeatHighWater(System.currentTimeMillis() / 1000)
            JoinOutcome.Success
        }.getOrElse { if (refusedByServer(it)) JoinOutcome.Refused else JoinOutcome.Failed }

    suspend fun renewOnStart(servers: List<ServerConfig>) {
        val current = secrets.seatLeaseToken() ?: return
        val holder = settings.seatHolder ?: return
        val server = servers.firstOrNull { it.id == settings.seatServerId } ?: return
        runCatching {
            val lease = seatClient.renew(server, holder, bearer = current)
            secrets.setSeatLeaseToken(lease)
            settings.bumpSeatHighWater(System.currentTimeMillis() / 1000)
        }
    }
}
