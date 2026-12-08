package app.whelk.models

import app.whelk.core.adapter.AdapterError
import app.whelk.core.event.WhelkJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

data class Agent(
    val id: String,
    val name: String,
    val mascot: String,
    val soul: String,
    val workspaces: List<String>,
    val route: String?,
    val rung: String?,
    val createdAt: Long,
    val updatedAt: Long,
)

data class HabitCadence(
    val every: String,
    val minute: Int?,
    val minuteOfDay: Int?,
    val weekday: Int?,
)

data class Habit(
    val id: String,
    val agent: String,
    val prompt: String,
    val cadence: HabitCadence,
    val offsetMinutes: Long,
    val paused: Boolean,
    val createdAt: Long,
    val lastRunAt: Long?,
    val lastOutcome: String?,
)

class AgentClient(
    baseUrl: String,
    private val token: String?,
    private val transport: HttpTransport = UrlTransport,
) {
    private val root = baseUrl.trimEnd('/')

    fun agents(): List<Agent> =
        AgentParser.parseAgents(send("GET", "agents", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun agent(id: String): Agent = decodeAgent(send("GET", "agents/${ServerModels.encodedPath(id)}", null).body)

    fun createAgent(
        name: String,
        mascot: String,
        soul: String,
    ): Agent {
        val body =
            buildJsonObject {
                put("name", name)
                put("mascot", mascot)
                put("soul", soul)
            }
        return decodeAgent(send("POST", "agents", body.toString()).body)
    }

    fun updateSoul(
        id: String,
        soul: String,
    ): Agent {
        val body = buildJsonObject { put("soul", soul) }
        return decodeAgent(send("PUT", "agents/${ServerModels.encodedPath(id)}", body.toString()).body)
    }

    fun forgetAgent(id: String) {
        send("DELETE", "agents/${ServerModels.encodedPath(id)}", null)
    }

    fun openConversation(id: String): String =
        AgentParser.parseSessionId(send("POST", "agents/${ServerModels.encodedPath(id)}/conversation", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun memory(id: String): List<MemoryEntry> =
        ConnectorSetupParser.parseMemory(send("GET", "agents/${ServerModels.encodedPath(id)}/memory", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun addMemory(
        id: String,
        text: String,
    ): MemoryEntry {
        val body = buildJsonObject { put("text", text) }
        return decodeMemory(send("POST", "agents/${ServerModels.encodedPath(id)}/memory", body.toString()).body)
    }

    fun editMemory(
        id: String,
        entry: Long,
        text: String,
    ): MemoryEntry {
        val body = buildJsonObject { put("text", text) }
        return decodeMemory(send("PUT", "agents/${ServerModels.encodedPath(id)}/memory/$entry", body.toString()).body)
    }

    fun forgetMemory(
        id: String,
        entry: Long,
    ): List<Long> =
        ConnectorSetupParser.parseRemoved(
            send("DELETE", "agents/${ServerModels.encodedPath(id)}/memory/$entry", null).body,
        ) ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun habits(id: String): List<Habit> =
        AgentParser.parseHabits(send("GET", "agents/${ServerModels.encodedPath(id)}/habits", null).body)
            ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    fun pauseHabit(
        id: String,
        habit: String,
        paused: Boolean,
    ): Habit {
        val body = buildJsonObject { put("paused", paused) }
        val path = "agents/${ServerModels.encodedPath(id)}/habits/${ServerModels.encodedPath(habit)}/pause"
        return decodeHabit(send("POST", path, body.toString()).body)
    }

    fun runHabit(
        id: String,
        habit: String,
    ) {
        send("POST", "agents/${ServerModels.encodedPath(id)}/habits/${ServerModels.encodedPath(habit)}/run", null)
    }

    fun forgetHabit(
        id: String,
        habit: String,
    ) {
        send("DELETE", "agents/${ServerModels.encodedPath(id)}/habits/${ServerModels.encodedPath(habit)}", null)
    }

    private fun decodeAgent(body: String): Agent =
        AgentParser.parseAgent(body) ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    private fun decodeMemory(body: String): MemoryEntry =
        AgentParser.parseMemoryEntry(body) ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    private fun decodeHabit(body: String): Habit =
        AgentParser.parseHabit(body) ?: throw TransportFailure(AdapterError.ServerAnswerUnreadable)

    private fun send(
        method: String,
        path: String,
        body: String?,
    ): HttpReply {
        val reply = transport.call(method, "$root/$path", token, body)
        if (reply.status !in 200..299) throw TransportFailure(ServerModels.failureFor(reply))
        return reply
    }
}

object AgentParser {
    fun parseAgents(body: String): List<Agent>? {
        val rows = objectOf(body)?.get("agents") as? JsonArray ?: return null
        return rows.mapNotNull { (it as? JsonObject)?.let(::agent) }
    }

    fun parseAgent(body: String): Agent? = objectOf(body)?.let(::agent)

    fun parseSessionId(body: String): String? = objectOf(body)?.text("session_id")

    fun parseMemoryEntry(body: String): MemoryEntry? {
        val row = objectOf(body) ?: return null
        val id = row.long("id") ?: return null
        return MemoryEntry(
            id = id,
            text = row.text("text").orEmpty(),
            tags = row.strings("tags"),
            parentId = row.long("parent_id"),
            createdAt = row.long("created_at") ?: 0L,
        )
    }

    fun parseHabits(body: String): List<Habit>? {
        val rows = objectOf(body)?.get("habits") as? JsonArray ?: return null
        return rows.mapNotNull { (it as? JsonObject)?.let(::habit) }
    }

    fun parseHabit(body: String): Habit? = objectOf(body)?.let(::habit)

    private fun agent(row: JsonObject): Agent? {
        val id = row.text("id") ?: return null
        val name = row.text("name") ?: return null
        return Agent(
            id = id,
            name = name,
            mascot = row.text("mascot").orEmpty(),
            soul = row.text("soul").orEmpty(),
            workspaces = row.strings("workspaces"),
            route = row.text("route"),
            rung = row.text("rung"),
            createdAt = row.long("created_at") ?: 0L,
            updatedAt = row.long("updated_at") ?: 0L,
        )
    }

    private fun habit(row: JsonObject): Habit? {
        val id = row.text("id") ?: return null
        val agent = row.text("agent") ?: return null
        val cadence = row["cadence"] as? JsonObject ?: return null
        return Habit(
            id = id,
            agent = agent,
            prompt = row.text("prompt").orEmpty(),
            cadence =
                HabitCadence(
                    every = cadence.text("every") ?: return null,
                    minute = cadence.int("minute"),
                    minuteOfDay = cadence.int("minute_of_day"),
                    weekday = cadence.int("weekday"),
                ),
            offsetMinutes = row.long("offset_minutes") ?: 0L,
            paused = row.flag("paused"),
            createdAt = row.long("created_at") ?: 0L,
            lastRunAt = row.long("last_run_at"),
            lastOutcome = row.text("last_outcome"),
        )
    }

    private fun objectOf(body: String): JsonObject? =
        runCatching { WhelkJson.parseToJsonElement(body) as? JsonObject }.getOrNull()

    private fun JsonObject.text(key: String): String? =
        (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull?.takeIf { it.isNotEmpty() }

    private fun JsonObject.flag(key: String): Boolean = (this[key] as? JsonPrimitive)?.booleanOrNull == true

    private fun JsonObject.long(key: String): Long? = (this[key] as? JsonPrimitive)?.longOrNull

    private fun JsonObject.int(key: String): Int? = (this[key] as? JsonPrimitive)?.intOrNull

    private fun JsonObject.strings(key: String): List<String> =
        (this[key] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content }
}
