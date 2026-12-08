package app.whelk.core.sync

import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import java.net.InetSocketAddress

internal fun respond(
    exchange: HttpExchange,
    status: Int,
    body: String,
) {
    val bytes = body.encodeToByteArray()
    exchange.sendResponseHeaders(status, if (bytes.isEmpty()) -1 else bytes.size.toLong())
    exchange.responseBody.use { it.write(bytes) }
}

internal fun segmentServer(
    batchRoute: Boolean = true,
    posts: MutableList<String> = mutableListOf(),
): HttpServer {
    val store = mutableListOf<JsonObject>()
    val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
    server.createContext("/") { exchange ->
        val path = exchange.requestURI.path
        if (exchange.requestMethod == "POST") posts.add(path.substringAfterLast('/'))
        when {
            exchange.requestMethod == "POST" && path.endsWith("/segments/batch") -> {
                if (!batchRoute) {
                    respond(exchange, 404, """{"error":"no such sync route"}""")
                    return@createContext
                }
                val body = Json.parseToJsonElement(exchange.requestBody.readBytes().decodeToString()).jsonObject
                val cursors = body["segments"]!!.jsonArray.map { stored(store, it.jsonObject) }
                respond(
                    exchange,
                    201,
                    buildJsonObject { put("cursors", JsonArray(cursors.map { JsonPrimitive(it) })) }.toString(),
                )
            }
            exchange.requestMethod == "POST" -> {
                val body = Json.parseToJsonElement(exchange.requestBody.readBytes().decodeToString()).jsonObject
                respond(exchange, 201, buildJsonObject { put("cursor", stored(store, body)) }.toString())
            }
            exchange.requestMethod == "GET" -> {
                val since =
                    (exchange.requestURI.query ?: "")
                        .split("&")
                        .firstOrNull { it.startsWith("since=") }
                        ?.substringAfter("since=")
                        ?.toIntOrNull() ?: 0
                respond(
                    exchange,
                    200,
                    buildJsonObject {
                        put("segments", JsonArray(store.drop(since)))
                        put("next", store.size)
                    }.toString(),
                )
            }
            else -> respond(exchange, 404, "{}")
        }
    }
    server.start()
    return server
}

private fun stored(
    store: MutableList<JsonObject>,
    body: JsonObject,
): Int {
    val cursor = store.size
    store.add(
        buildJsonObject {
            put("cursor", cursor)
            put("conversation", body["conversation"]!!.jsonPrimitive.content)
            put("device", body["device"]!!.jsonPrimitive.content)
            put("seq", body["seq"]!!.jsonPrimitive.long)
            put("sealed", body["sealed"]!!.jsonPrimitive.content)
        },
    )
    return cursor
}
