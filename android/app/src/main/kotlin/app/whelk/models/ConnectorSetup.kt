package app.whelk.models

import app.whelk.core.event.WhelkJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull

data class SetupField(
    val setting: String,
    val label: String,
    val secret: Boolean,
    val placeholder: String,
    val choices: List<String>,
    val isSet: Boolean,
    val value: String = "",
)

data class ConnectorSetup(
    val id: String,
    val displayName: String,
    val badged: Boolean,
    val flow: String,
    val checkable: Boolean,
    val state: String,
    val reason: String?,
    val needsNode: Boolean,
    val guide: List<String>,
    val fields: List<SetupField>,
)

data class ConnectorSetupList(
    val connectors: List<ConnectorSetup>,
    val nodePresent: Boolean,
)

data class CheckResult(
    val ok: Boolean,
    val detail: String,
)

data class BrowserDetection(
    val browser: String?,
    val node: Boolean,
    val safaridriver: Boolean,
)

data class McpServerRow(
    val id: String,
    val url: String,
    val seats: Boolean,
    val hasBearer: Boolean,
    val healthy: Boolean,
    val problem: String?,
)

data class MemoryEntry(
    val id: Long,
    val text: String,
    val tags: List<String>,
    val parentId: Long?,
    val createdAt: Long,
)

data class BrainEpisode(
    val uuid: String,
    val text: String,
    val label: String,
)

data class StyleProfileView(
    val enabled: Boolean,
    val profile: String?,
    val builtAt: String?,
    val sampleSize: Long,
    val edited: Boolean,
)

sealed interface SetupAccess {
    data object Member : SetupAccess

    data class Operator(
        val setup: ConnectorSetupList,
        val mcp: List<McpServerRow>,
    ) : SetupAccess
}

object ConnectorSetupParser {
    fun parseList(body: String): ConnectorSetupList? {
        val root = objectOf(body) ?: return null
        val rows = root["connectors"] as? JsonArray ?: return null
        return ConnectorSetupList(
            connectors = rows.mapNotNull { (it as? JsonObject)?.let(::connector) },
            nodePresent = root.flag("node_present"),
        )
    }

    fun parseCheck(body: String): CheckResult? {
        val root = objectOf(body) ?: return null
        return CheckResult(root.flag("ok"), root.text("detail").orEmpty())
    }

    fun parseBrowser(body: String): BrowserDetection? {
        val root = objectOf(body) ?: return null
        return BrowserDetection(root.text("browser"), root.flag("node"), root.flag("safaridriver"))
    }

    fun parseMcp(body: String): List<McpServerRow>? {
        val rows = objectOf(body)?.get("servers") as? JsonArray ?: return null
        return rows.mapNotNull { element ->
            val row = element as? JsonObject ?: return@mapNotNull null
            val id = row.text("id") ?: return@mapNotNull null
            McpServerRow(
                id = id,
                url = row.text("url").orEmpty(),
                seats = row.flag("seats"),
                hasBearer = row.flag("has_bearer"),
                healthy = row.flag("healthy"),
                problem = row.text("problem"),
            )
        }
    }

    fun parseMemory(body: String): List<MemoryEntry>? {
        val rows = objectOf(body)?.get("entries") as? JsonArray ?: return null
        return rows.mapNotNull { element ->
            val row = element as? JsonObject ?: return@mapNotNull null
            val id = row.long("id") ?: return@mapNotNull null
            MemoryEntry(
                id = id,
                text = row.text("text").orEmpty(),
                tags = row.strings("tags"),
                parentId = row.long("parent_id"),
                createdAt = row.long("created_at") ?: 0L,
            )
        }
    }

    fun parseRemoved(body: String): List<Long>? {
        val ids = objectOf(body)?.get("removed") as? JsonArray ?: return null
        return ids.mapNotNull { (it as? JsonPrimitive)?.longOrNull }
    }

    fun parseBrainEpisodes(body: String): List<BrainEpisode>? {
        val rows = objectOf(body)?.get("episodes") as? JsonArray ?: return null
        return rows.mapNotNull { element ->
            val row = element as? JsonObject ?: return@mapNotNull null
            val uuid = row.text("uuid") ?: return@mapNotNull null
            BrainEpisode(
                uuid = uuid,
                text = row.text("text").orEmpty(),
                label = row.text("label").orEmpty(),
            )
        }
    }

    fun parseBrainMessage(body: String): String? = objectOf(body)?.text("message")

    fun parseStyleProfile(body: String): StyleProfileView? {
        val root = objectOf(body) ?: return null
        return StyleProfileView(
            enabled = root.flag("enabled"),
            profile = root.text("profile"),
            builtAt = root.text("built_at"),
            sampleSize = root.long("sample_size") ?: 0L,
            edited = root.flag("edited"),
        )
    }

    fun parseStyleBuilt(body: String): Long = objectOf(body)?.long("built") ?: 0L

    private fun connector(row: JsonObject): ConnectorSetup? {
        val id = row.text("id") ?: return null
        return ConnectorSetup(
            id = id,
            displayName = row.text("display_name") ?: id,
            badged = row.flag("badged"),
            flow = row.text("flow") ?: "settings",
            checkable = row.flag("checkable"),
            state = row.text("state") ?: "broken",
            reason = row.text("reason"),
            needsNode = row.flag("needs_node"),
            guide = row.strings("guide"),
            fields = (row["fields"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.let(::field) },
        )
    }

    private fun field(row: JsonObject): SetupField? {
        val setting = row.text("setting") ?: return null
        return SetupField(
            setting = setting,
            label = row.text("label") ?: setting,
            secret = row.flag("secret"),
            placeholder = row.text("placeholder").orEmpty(),
            choices = row.strings("choices"),
            isSet = row.flag("set"),
            value = if (row.flag("secret")) "" else row.text("value").orEmpty(),
        )
    }

    private fun objectOf(body: String): JsonObject? =
        runCatching { WhelkJson.parseToJsonElement(body) as? JsonObject }.getOrNull()

    private fun JsonObject.text(key: String): String? =
        (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull?.takeIf { it.isNotEmpty() }

    private fun JsonObject.flag(key: String): Boolean = (this[key] as? JsonPrimitive)?.booleanOrNull == true

    private fun JsonObject.long(key: String): Long? = (this[key] as? JsonPrimitive)?.longOrNull

    private fun JsonObject.strings(key: String): List<String> =
        (this[key] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content }
}
