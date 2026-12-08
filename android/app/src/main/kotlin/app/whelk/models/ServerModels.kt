package app.whelk.models

import app.whelk.core.adapter.AdapterError
import app.whelk.core.event.WhelkJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import uniffi.whelk_core.ServerExposure
import uniffi.whelk_core.serverExposure
import java.io.IOException
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.SocketTimeoutException
import java.net.URL
import java.net.URLEncoder

class TransportFailure(
    val error: AdapterError,
) : Exception()

data class DiskUse(
    val modelsBytes: Long,
    val freeBytes: Long,
    val budgetBytes: Long?,
)

data class ServerHealth(
    val version: String?,
    val channel: String?,
    val modelReady: Boolean,
    val model: String?,
    val modelGap: String?,
    val disk: DiskUse?,
)

sealed interface HealthState {
    data class Up(
        val health: ServerHealth,
    ) : HealthState

    data class Down(
        val error: AdapterError,
        val answers: Boolean,
    ) : HealthState
}

data class PulledModel(
    val repo: String,
    val commit: String,
    val sizeBytes: Long,
    val verified: Boolean,
)

data class PullProgress(
    val repo: String,
    val state: String,
    val bytesDone: Long,
    val bytesTotal: Long,
    val error: String?,
) {
    val running: Boolean get() = state == "running"

    val fraction: Float
        get() = if (bytesTotal <= 0) 0f else (bytesDone.toFloat() / bytesTotal).coerceIn(0f, 1f)
}

data class OperatorModels(
    val pulled: List<PulledModel>,
    val pulls: List<PullProgress>,
    val activeModel: String?,
)

sealed interface ModelsAccess {
    data class Operator(
        val models: OperatorModels,
    ) : ModelsAccess

    data object Member : ModelsAccess
}

data class UpdateStatus(
    val latest: String,
    val available: Boolean,
    val autoUpdate: Boolean,
)

data class HttpReply(
    val status: Int,
    val body: String,
)

fun interface HttpTransport {
    fun call(
        method: String,
        url: String,
        token: String?,
        body: String?,
    ): HttpReply
}

object UrlTransport : HttpTransport {
    private const val TIMEOUT_MILLIS = 8_000

    override fun call(
        method: String,
        url: String,
        token: String?,
        body: String?,
    ): HttpReply {
        when (serverExposure(url)) {
            ServerExposure.EXPOSED -> throw TransportFailure(AdapterError.CleartextToPublicHost)
            ServerExposure.AMBIGUOUS_HOST -> throw TransportFailure(AdapterError.AmbiguousHostLiteral)
            else -> Unit
        }
        val connection =
            try {
                URL(url).openConnection() as HttpURLConnection
            } catch (failure: IOException) {
                throw TransportFailure(AdapterError.InvalidBaseUrl(url))
            }
        try {
            connection.requestMethod = method
            connection.connectTimeout = TIMEOUT_MILLIS
            connection.readTimeout = TIMEOUT_MILLIS
            connection.useCaches = false
            token?.takeIf { it.isNotBlank() }?.let { connection.setRequestProperty("Authorization", "Bearer $it") }
            if (body != null) {
                connection.doOutput = true
                connection.setRequestProperty("Content-Type", "application/json")
                connection.outputStream.use { it.write(body.encodeToByteArray()) }
            }
            val status = connection.responseCode
            val stream = if (status in 200..299) connection.inputStream else connection.errorStream
            val text = stream?.use { it.readBytes().decodeToString() }.orEmpty()
            return HttpReply(status, text)
        } catch (failure: SocketTimeoutException) {
            throw TransportFailure(AdapterError.Network(AdapterError.Kind.TIMED_OUT, failure.message.orEmpty()))
        } catch (failure: ConnectException) {
            throw TransportFailure(AdapterError.Network(AdapterError.Kind.CANNOT_CONNECT, failure.message.orEmpty()))
        } catch (failure: IOException) {
            throw TransportFailure(AdapterError.Network(AdapterError.Kind.CONNECTION_LOST, failure.message.orEmpty()))
        } finally {
            connection.disconnect()
        }
    }
}

class ServerModels(
    baseUrl: String,
    private val token: String?,
    private val transport: HttpTransport = UrlTransport,
) {
    private val root = baseUrl.trimEnd('/')

    fun health(): HealthState {
        val failure =
            try {
                val reply = transport.call("GET", "$root/app", token, null)
                if (reply.status in 200..299) {
                    parseHealth(reply.body)?.let { return HealthState.Up(it) }
                    AdapterError.ServerAnswerUnreadable
                } else {
                    failureFor(reply)
                }
            } catch (failure: TransportFailure) {
                failure.error
            }
        return HealthState.Down(failure, answers = answers())
    }

    private fun answers(): Boolean =
        try {
            transport.call("GET", "$root/healthz", null, null).status in 200..299
        } catch (failure: TransportFailure) {
            false
        }

    fun access(): ModelsAccess {
        val reply =
            try {
                transport.call("GET", "$root/admin/models", token, null)
            } catch (failure: TransportFailure) {
                return ModelsAccess.Member
            }
        if (reply.status !in 200..299) return ModelsAccess.Member
        return parseOperatorModels(reply.body)?.let { ModelsAccess.Operator(it) } ?: ModelsAccess.Member
    }

    fun update(): UpdateStatus? =
        try {
            val reply = transport.call("GET", "$root/admin/update", token, null)
            if (reply.status in 200..299) parseUpdate(reply.body) else null
        } catch (failure: TransportFailure) {
            null
        }

    fun available(): List<String> = parseAvailable(send("GET", "v1/models", null).body)

    fun refresh(): OperatorModels =
        parseOperatorModels(send("GET", "admin/models", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun pull(
        repo: String,
        quant: String,
    ) {
        val body =
            buildJsonObject {
                put("repo", repo.trim())
                quant.trim().takeIf { it.isNotEmpty() }?.let { put("quant", it) }
            }
        send("POST", "admin/models/pull", body.toString())
    }

    fun delete(repo: String) {
        send("DELETE", "admin/models/${encodedPath(repo)}", null)
    }

    fun switchTo(repo: String) {
        setting("WHELK_MODEL_HOST_MODEL", repo)
    }

    fun setBudget(value: String) {
        setting("WHELK_MODEL_DISK_BUDGET_GB", value)
    }

    fun setupAccess(): SetupAccess {
        val setup =
            try {
                val reply = transport.call("GET", "$root/admin/connectors", token, null)
                if (reply.status !in 200..299) return SetupAccess.Member
                ConnectorSetupParser.parseList(reply.body) ?: return SetupAccess.Member
            } catch (failure: TransportFailure) {
                return SetupAccess.Member
            }
        return SetupAccess.Operator(setup, mcpServers())
    }

    fun connectors(): ConnectorSetupList =
        ConnectorSetupParser.parseList(send("GET", "admin/connectors", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun saveSettings(values: Map<String, String>) {
        send("POST", "admin/settings", stringObject(values).toString())
    }

    fun memoryEntries(): List<MemoryEntry> =
        ConnectorSetupParser.parseMemory(send("GET", "admin/connectors/memory/entries", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun forgetMemory(id: Long): List<Long> =
        ConnectorSetupParser.parseRemoved(send("DELETE", "admin/connectors/memory/entries/$id", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun brainEpisodes(): List<BrainEpisode> =
        ConnectorSetupParser.parseBrainEpisodes(send("GET", "admin/connectors/brain/episodes", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun forgetBrainEpisode(uuid: String): String =
        ConnectorSetupParser
            .parseBrainMessage(
                send("DELETE", "admin/connectors/brain/episodes/${encodedPath(uuid)}", null).body,
            ).orEmpty()

    fun styleProfile(): StyleProfileView =
        ConnectorSetupParser.parseStyleProfile(send("GET", "admin/connectors/style-profile", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun writeStyleProfile(profile: String) {
        send("POST", "admin/connectors/style-profile", stringObject(mapOf("profile" to profile)).toString())
    }

    fun rebuildStyleProfile(): Long =
        ConnectorSetupParser.parseStyleBuilt(send("POST", "admin/connectors/style-profile/rebuild", null).body)

    fun deleteStyleProfile() {
        send("DELETE", "admin/connectors/style-profile", null)
    }

    fun checkConnector(
        id: String,
        values: Map<String, String>,
    ): CheckResult =
        ConnectorSetupParser.parseCheck(
            send("POST", "admin/connectors/${encodedPath(id)}/check", stringObject(values).toString()).body,
        ) ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun connectGithub(token: String) {
        send("POST", "admin/connectors/github/token", stringObject(mapOf("token" to token.trim())).toString())
    }

    fun browserDetect(): BrowserDetection =
        ConnectorSetupParser.parseBrowser(send("GET", "admin/connectors/browser/detect", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun mcpServers(): List<McpServerRow> =
        try {
            val reply = transport.call("GET", "$root/admin/mcp/servers", token, null)
            if (reply.status in 200..299) ConnectorSetupParser.parseMcp(reply.body).orEmpty() else emptyList()
        } catch (failure: TransportFailure) {
            emptyList()
        }

    fun addMcpServer(
        id: String,
        url: String,
        bearer: String,
        seats: Boolean,
    ) {
        val body =
            buildJsonObject {
                put("id", id.trim())
                put("url", url.trim())
                bearer.trim().takeIf { it.isNotEmpty() }?.let { put("bearer", it) }
                put("seats", seats)
            }
        send("POST", "admin/mcp/servers", body.toString())
    }

    fun removeMcpServer(id: String) {
        send("DELETE", "admin/mcp/servers/${encodedPath(id)}", null)
    }

    private fun stringObject(values: Map<String, String>): JsonObject =
        buildJsonObject { values.forEach { (key, value) -> put(key, value) } }

    private fun setting(
        name: String,
        value: String,
    ) {
        send("POST", "admin/settings", buildJsonObject { put(name, value) }.toString())
    }

    private fun send(
        method: String,
        path: String,
        body: String?,
    ): HttpReply {
        val reply = transport.call(method, "$root/$path", token, body)
        if (reply.status !in 200..299) throw TransportFailure(failureFor(reply))
        return reply
    }

    companion object {
        fun failureFor(reply: HttpReply): AdapterError = AdapterError.Http(reply.status, errorText(reply.body))

        fun errorText(body: String): String? {
            val parsed = runCatching { WhelkJson.parseToJsonElement(body) }.getOrNull()
            val said = (parsed as? JsonObject)?.get("error") as? JsonPrimitive
            return said?.contentOrNull
        }

        fun encodedPath(repo: String): String =
            repo.split('/').joinToString("/") { URLEncoder.encode(it, "UTF-8").replace("+", "%20") }

        fun budgetValue(input: String): String? {
            val text = input.trim()
            if (text.isEmpty()) return ""
            return text.takeIf { it.all(Char::isDigit) && it.toLongOrNull()?.let { gb -> gb > 0 } == true }
        }

        fun parseHealth(body: String): ServerHealth? {
            val app = objectOf(body) ?: return null
            if (app["protocol"]?.longOrNull() == null) return null
            val disk = app["disk"] as? JsonObject
            return ServerHealth(
                version = app.text("version"),
                channel = app.text("channel"),
                modelReady = (app["model_ready"] as? JsonPrimitive)?.booleanOrNull == true,
                model = app.text("model"),
                modelGap = app.text("model_gap"),
                disk =
                    disk?.let {
                        DiskUse(
                            modelsBytes = it["models_bytes"].longOrZero(),
                            freeBytes = it["free_bytes"].longOrZero(),
                            budgetBytes = it["budget_bytes"]?.longOrNull(),
                        )
                    },
            )
        }

        fun parseOperatorModels(body: String): OperatorModels? {
            val answer = objectOf(body) ?: return null
            val models = answer["models"] as? JsonArray ?: return null
            val pulls = answer["pulls"] as? JsonArray
            return OperatorModels(
                pulled =
                    models.mapNotNull { entry ->
                        val manifest = entry as? JsonObject ?: return@mapNotNull null
                        val files = (manifest["files"] as? JsonArray).orEmpty()
                        PulledModel(
                            repo = manifest.text("repo") ?: return@mapNotNull null,
                            commit = manifest.text("commit").orEmpty(),
                            sizeBytes = files.sumOf { (it as? JsonObject)?.get("size").longOrZero() },
                            verified =
                                files.isNotEmpty() &&
                                    files.all { !(it as? JsonObject).text("sha256").isNullOrEmpty() },
                        )
                    },
                pulls =
                    pulls.orEmpty().mapNotNull { entry ->
                        val pull = entry as? JsonObject ?: return@mapNotNull null
                        PullProgress(
                            repo = pull.text("repo") ?: return@mapNotNull null,
                            state = pull.text("state").orEmpty(),
                            bytesDone = pull["bytes_done"].longOrZero(),
                            bytesTotal = pull["bytes_total"].longOrZero(),
                            error = pull.text("error"),
                        )
                    },
                activeModel = (answer["host"] as? JsonObject).text("model"),
            )
        }

        fun parseUpdate(body: String): UpdateStatus? {
            val answer = objectOf(body) ?: return null
            val available = (answer["available"] as? JsonPrimitive)?.booleanOrNull ?: return null
            return UpdateStatus(
                latest = answer.text("latest").orEmpty(),
                available = available,
                autoUpdate = (answer["auto_update"] as? JsonPrimitive)?.booleanOrNull ?: false,
            )
        }

        fun parseAvailable(body: String): List<String> =
            (objectOf(body)?.get("data") as? JsonArray)
                .orEmpty()
                .mapNotNull { (it as? JsonObject).text("id") }
                .filterNot { it.startsWith("whelk/") }

        private fun objectOf(body: String): JsonObject? =
            runCatching { WhelkJson.parseToJsonElement(body) as? JsonObject }.getOrNull()

        private fun JsonObject?.text(key: String): String? =
            (this?.get(key) as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() }

        private fun JsonElement?.longOrNull(): Long? = (this as? JsonPrimitive)?.longOrNull

        private fun JsonElement?.longOrZero(): Long = longOrNull() ?: 0L
    }
}
