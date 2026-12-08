package app.whelk.core.routing

import app.whelk.core.adapter.ChatRequest
import app.whelk.core.event.ErrorCode
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.SessionError
import app.whelk.core.ondevice.OnDeviceEngine
import app.whelk.core.storage.ServerConfig
import uniffi.whelk_core.Availability
import uniffi.whelk_core.PinnedRule
import uniffi.whelk_core.Placement
import uniffi.whelk_core.RosterRow
import uniffi.whelk_core.RosterServer
import uniffi.whelk_core.RouterTask
import uniffi.whelk_core.RoutingPreference
import uniffi.whelk_core.RoutingRefusal
import uniffi.whelk_core.TurnRouting
import uniffi.whelk_core.automaticServer
import uniffi.whelk_core.fitsOnDevice
import uniffi.whelk_core.routeTurn
import uniffi.whelk_core.routingRefusalKey

sealed interface Route {
    val movedBecause: RoutingRefusal?

    data class OnDevice(
        val engine: OnDeviceEngine,
        val server: ServerConfig,
        override val movedBecause: RoutingRefusal? = null,
    ) : Route

    data class Server(
        val server: ServerConfig,
        val model: String,
        override val movedBecause: RoutingRefusal? = null,
    ) : Route

    data class Unroutable(
        val reason: String,
    ) : Route {
        override val movedBecause: RoutingRefusal? = null

        fun error(message: String): SessionError =
            SessionError(
                code = ErrorCode.UNKNOWN,
                message = message,
                underlying = "router: $reason",
                messageKey = ErrorReason.of(reason),
            )
    }
}

object ModelRouter {
    suspend fun route(
        request: ChatRequest,
        preference: RoutingPreference,
        engine: OnDeviceEngine?,
        servers: List<ServerConfig>,
        automatic: Boolean = false,
        task: RouterTask = RouterTask.GENERAL,
        rules: List<PinnedRule> = emptyList(),
        serverId: String? = null,
        model: String? = null,
        lastUsedModel: String? = null,
    ): Route {
        val placement =
            routeTurn(
                TurnRouting(
                    preference = preference,
                    automatic = automatic,
                    task = task,
                    rules = rules,
                    roster = servers.map { it.forRouting() },
                    serverId = serverId,
                    model = model,
                    lastUsedModel = lastUsedModel,
                    onDeviceModel = engine?.modelId,
                    onDeviceAvailability = onDeviceAvailability(request, engine),
                ),
            )
        return when (placement) {
            is Placement.Refuse -> Route.Unroutable(routingRefusalKey(placement.reason))
            is Placement.Run -> {
                val row =
                    servers.firstOrNull { it.id == placement.candidate.serverId }
                        ?: return Route.Unroutable(routingRefusalKey(RoutingRefusal.NO_SERVER))
                val moved = placement.movedBecause
                if (placement.candidate.onDevice) {
                    engine?.let { Route.OnDevice(it, row, moved) }
                        ?: Route.Unroutable(routingRefusalKey(RoutingRefusal.ON_DEVICE_UNSUPPORTED))
                } else {
                    Route.Server(row, placement.candidate.model, moved)
                }
            }
        }
    }

    fun automaticRow(servers: List<ServerConfig>): ServerConfig? {
        val id = automaticServer(servers.map { RosterRow(id = it.id, kind = it.kind.wire) }) ?: return null
        return servers.firstOrNull { it.id == id }
    }

    private suspend fun onDeviceAvailability(
        request: ChatRequest,
        engine: OnDeviceEngine?,
    ): Availability {
        if (engine == null) return Availability.UNSUPPORTED
        return when (engine.availability()) {
            is OnDeviceEngine.Availability.Unsupported -> Availability.UNSUPPORTED
            is OnDeviceEngine.Availability.Downloadable -> Availability.NOT_DOWNLOADED
            is OnDeviceEngine.Availability.Available ->
                if (fits(request, engine)) {
                    Availability.AVAILABLE
                } else {
                    Availability.TOO_LONG_FOR_THIS_TURN
                }
        }
    }

    fun fits(
        request: ChatRequest,
        engine: OnDeviceEngine,
    ): Boolean =
        fitsOnDevice(
            characters =
                (
                    request.messages.sumOf { it.content.length } +
                        (request.systemPrompt?.length ?: 0)
                ).toUInt(),
            hasAttachments = request.messages.any { it.attachments.isNotEmpty() },
            acceptsImages = engine.acceptsImages,
            inputTokenLimit = engine.inputTokenLimit?.toUInt(),
        )

    private fun ServerConfig.forRouting() =
        RosterServer(
            id = id,
            kind = kind.wire,
            modelIds = cachedModels.map { it.id },
            defaultModel = defaultModel,
        )
}
