package app.whelk.core.storage

import android.content.Context
import app.whelk.core.adapter.AnthropicCompatAdapter
import app.whelk.core.adapter.Dialect
import app.whelk.core.adapter.InferenceAdapter
import app.whelk.core.adapter.ModelInfo
import app.whelk.core.adapter.OpenAICompatAdapter
import app.whelk.core.adapter.TransportStatus
import app.whelk.core.adapter.UpstreamAnswer
import app.whelk.core.event.WhelkJson
import app.whelk.core.ondevice.OnDeviceAdapter
import app.whelk.core.ondevice.OnDeviceEngine
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.withContext
import kotlinx.serialization.builtins.ListSerializer
import uniffi.whelk_core.OverlayInvite
import uniffi.whelk_core.PairingCode
import uniffi.whelk_core.PresetOrigin
import uniffi.whelk_core.RosterEntry
import uniffi.whelk_core.SharedPreset
import uniffi.whelk_core.encodePairingCode
import uniffi.whelk_core.overlayInviteDecode
import uniffi.whelk_core.overlayInviteStorageKey
import uniffi.whelk_record.ServerRow
import java.util.UUID

enum class ServerKind(
    val wire: String,
) {
    OPENAI_COMPAT("openai_compat"),
    ANTHROPIC("anthropic"),

    ON_DEVICE("on_device"),

    OPENCODE("opencode"),

    WHELK_DAEMON("whelk_daemon"),

    ACP_DSH("acp_dsh"),
    ;

    val isCloud: Boolean get() = this == ANTHROPIC

    val isOnDevice: Boolean get() = this == ON_DEVICE

    val isAgentBackend: Boolean get() = this == OPENCODE || this == WHELK_DAEMON || this == ACP_DSH

    val sessionPath: String get() = if (this == ACP_DSH) "session/dsh" else "session"

    val isChatBackend: Boolean
        get() =
            when (this) {
                OPENAI_COMPAT, ANTHROPIC, ON_DEVICE, WHELK_DAEMON -> true
                OPENCODE, ACP_DSH -> false
            }

    val displayName: String
        get() =
            when (this) {
                OPENAI_COMPAT -> "OpenAI-compatible"
                ANTHROPIC -> "Anthropic"
                ON_DEVICE -> "On device"
                OPENCODE -> "OpenCode"
                WHELK_DAEMON -> "Whelk Server"
                ACP_DSH -> "DeepSeek Harness"
            }

    companion object {
        fun fromWire(value: String): ServerKind = entries.firstOrNull { it.wire == value } ?: OPENAI_COMPAT
    }
}

data class ServerConfig(
    val id: String = UUID.randomUUID().toString(),
    val name: String,
    val baseUrl: String,
    val kind: ServerKind = ServerKind.OPENAI_COMPAT,
    val dialect: Dialect = Dialect.GENERIC,
    val defaultModel: String? = null,
    val hasApiKey: Boolean = false,
    val cachedModels: List<ModelInfo> = emptyList(),
    val workspace: String? = null,
    val sharedFrom: String? = null,
    val createdAt: Long = System.currentTimeMillis(),
)

class ServerStoreException(
    val kind: ServerKind,
) : Exception("no network adapter for server kind ${kind.wire}")

class ServerStore(
    private val context: Context,
    private val record: WhelkRecord,
    private val secrets: SecretStore,
    private val onDeviceEngine: OnDeviceEngine? = null,
) {
    private val store get() = record.store

    fun servers(): Flow<List<ServerConfig>> = record.observe({ it.touches("server") }) { loadServers() }

    suspend fun all(): List<ServerConfig> = withContext(Dispatchers.IO) { loadServers() }

    suspend fun server(id: String): ServerConfig? = withContext(Dispatchers.IO) { store.server(id)?.config() }

    suspend fun save(
        server: ServerConfig,
        apiKey: String? = null,
    ) = withContext(Dispatchers.IO) {
        apiKey?.let { secrets.setApiKey(server.id, it) }
        val hasKey = apiKey?.isNotEmpty() == true || (apiKey == null && server.hasApiKey)
        store.saveServer(server.row(hasKey))
    }

    suspend fun applyPairingCode(
        code: PairingCode,
        prober: AgentRouteProber = AgentRouteProber(),
        presetStore: PresetStore? = null,
    ): RosterApplyResult =
        withContext(Dispatchers.IO) {
            var added = 0
            val unreachable = mutableListOf<String>()
            val unsupported = mutableListOf<String>()
            val existing = loadServers()
            for (entry in code.servers) {
                val label = entry.name?.takeIf { it.isNotBlank() } ?: entry.urls.firstOrNull() ?: ""
                val reachable = prober.firstReachable(entry.urls)
                if (reachable == null) {
                    if (entry.urls.isNotEmpty()) unreachable += label
                    continue
                }
                val url = reachable.url
                val kind = ServerKind.entries.firstOrNull { it.wire == entry.kind }
                if (kind == null) {
                    unsupported += label
                    continue
                }
                val already = existing.firstOrNull { it.baseUrl == url }
                val offered = entry.workspace?.trim()?.takeIf { it.isNotBlank() }
                val config =
                    already?.let { held ->
                        held.copy(
                            baseUrl = url,
                            workspace = held.workspace?.takeIf { it.isNotBlank() } ?: offered,
                        )
                    } ?: ServerConfig(
                        name = entry.name?.takeIf { it.isNotBlank() } ?: kind.displayName,
                        baseUrl = url,
                        kind = kind,
                        sharedFrom = code.label?.takeIf { it.isNotBlank() },
                        workspace = offered,
                    )
                save(config, apiKey = entry.token)
                added += 1
            }
            RosterApplyResult(
                added = added,
                unreachable = unreachable,
                unsupported = unsupported,
                presetsInstalled = installPresets(code, presetStore),
                presetsRefused = code.presetsRefused.toInt(),
            )
        }

    private suspend fun installPresets(
        code: PairingCode,
        presetStore: PresetStore?,
    ): Int {
        if (presetStore == null) return 0
        var installed = 0
        for (preset in code.presets) {
            val stored =
                runCatching { presetStore.importShared(preset, PresetOrigin.TEAM) }.getOrNull()
            if (stored != null) installed += 1
        }
        return installed
    }

    suspend fun rosterCode(presets: List<SharedPreset> = emptyList()): RosterCode =
        withContext(Dispatchers.IO) {
            val entries =
                loadServers().filterNot { it.kind.isOnDevice }.map { server ->
                    val cloud = server.kind == ServerKind.ANTHROPIC
                    RosterEntry(
                        name = server.name,
                        urls = listOf(server.baseUrl),
                        token = if (cloud) null else secrets.apiKey(server.id),
                        kind = server.kind.wire,
                        workspace = server.workspace,
                        deviceKey = null,
                    )
                }
            if (entries.isEmpty()) return@withContext RosterCode()
            val out = encodePairingCode(entries, null, null, presets, keptInvite())
            RosterCode(out.url, out.problem)
        }

    private fun keptInvite(): OverlayInvite? =
        secrets.secret(overlayInviteStorageKey())?.let { overlayInviteDecode(it) }

    suspend fun serversWithheldFromACode(): List<ServerConfig> =
        withContext(Dispatchers.IO) {
            loadServers().filter {
                it.kind == ServerKind.ANTHROPIC && secrets.apiKey(it.id) != null
            }
        }

    suspend fun delete(serverId: String) =
        withContext(Dispatchers.IO) {
            secrets.clearApiKey(serverId)
            store.deleteServer(serverId)
        }

    suspend fun refreshModels(server: ServerConfig): List<ServerConfigModels> =
        withContext(Dispatchers.IO) {
            val models = adapter(server).models()
            save(server.copy(cachedModels = models))
            listOf(ServerConfigModels(server.id, models))
        }

    fun adapter(
        server: ServerConfig,
        conversationId: String? = null,
        onUpstreamAnswered: ((UpstreamAnswer) -> Unit)? = null,
        onTransportStatus: ((TransportStatus) -> Unit)? = null,
    ): InferenceAdapter =
        when (server.kind) {
            ServerKind.OPENAI_COMPAT ->
                OpenAICompatAdapter(
                    context = context,
                    baseUrl = server.baseUrl,
                    apiKey = secrets.apiKey(server.id),
                    dialect = server.dialect,
                    conversationId = conversationId,
                    onUpstreamAnswered = onUpstreamAnswered,
                    onTransportStatus = onTransportStatus,
                )

            ServerKind.ANTHROPIC ->
                AnthropicCompatAdapter(
                    context = context,
                    baseUrl = server.baseUrl,
                    apiKey = secrets.apiKey(server.id),
                )

            ServerKind.ON_DEVICE ->
                onDeviceEngine?.let(::OnDeviceAdapter) ?: throw ServerStoreException(server.kind)

            ServerKind.WHELK_DAEMON ->
                OpenAICompatAdapter(
                    context = context,
                    baseUrl = server.baseUrl,
                    apiKey = secrets.apiKey(server.id),
                    dialect = Dialect.GENERIC,
                    conversationId = conversationId,
                    onUpstreamAnswered = onUpstreamAnswered,
                    onTransportStatus = onTransportStatus,
                )

            ServerKind.OPENCODE ->
                throw ServerStoreException(server.kind)

            ServerKind.ACP_DSH ->
                throw ServerStoreException(server.kind)
        }

    private fun loadServers(): List<ServerConfig> = store.servers().map { it.config() }
}

data class ServerConfigModels(
    val serverId: String,
    val models: List<ModelInfo>,
)

private fun ServerConfig.row(hasKey: Boolean): ServerRow =
    ServerRow(
        id = id,
        name = name,
        baseUrl = baseUrl,
        kind = kind.wire,
        dialect = dialect.wire,
        defaultModel = defaultModel,
        hasApiKey = hasKey,
        workspace = workspace,
        cachedModelsJson = WhelkJson.encodeToString(ListSerializer(ModelInfo.serializer()), cachedModels),
        createdAt = createdAt,
        sharedFrom = sharedFrom,
    )

private fun ServerRow.config(): ServerConfig =
    ServerConfig(
        id = id,
        name = name,
        baseUrl = baseUrl,
        kind = ServerKind.fromWire(kind),
        dialect = Dialect.fromWire(dialect),
        defaultModel = defaultModel,
        hasApiKey = hasApiKey,
        cachedModels =
            cachedModelsJson?.let { json ->
                runCatching {
                    WhelkJson.decodeFromString(ListSerializer(ModelInfo.serializer()), json)
                }.getOrDefault(emptyList())
            } ?: emptyList(),
        workspace = workspace,
        sharedFrom = sharedFrom,
        createdAt = createdAt,
    )
