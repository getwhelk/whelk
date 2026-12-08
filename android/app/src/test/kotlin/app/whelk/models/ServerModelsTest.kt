package app.whelk.models

import app.whelk.core.adapter.AdapterError
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ServerModelsTest {
    private val app =
        """{"name":"whelk-hub","version":"2026.10.14","protocol":3,"channel":"beta","model_ready":true,
        |"model":"acme/tiny","disk":{"models_bytes":4000,"free_bytes":9000,"budget_bytes":20000}}
        """.trimMargin()

    private val admin =
        """{"root":"/m","models":[
        |{"repo":"acme/tiny","commit":"0123456789abcdef","files":[{"path":"a","size":10,"sha256":"aa"},{"path":"b","size":5,"sha256":"bb"}]},
        |{"repo":"acme/loose","commit":"fedcba9876543210","files":[{"path":"a","size":7}]}],
        |"pulls":[{"repo":"acme/big","revision":"main","state":"running","bytes_done":25,"bytes_total":100}],
        |"host":{"state":"ready","model":"acme/tiny"},"certified":{}}
        """.trimMargin()

    private fun transport(vararg routes: Pair<String, HttpReply>): HttpTransport =
        HttpTransport { method, url, _, _ ->
            routes.toMap()["$method ${url.substringAfter("//")}"]
                ?: throw TransportFailure(AdapterError.Network(AdapterError.Kind.CANNOT_CONNECT, "refused"))
        }

    @Test
    fun healthReadsTheAppAnswer() {
        val health = ServerModels.parseHealth(app)!!
        assertEquals("beta", health.channel)
        assertTrue(health.modelReady)
        assertEquals("acme/tiny", health.model)
        assertEquals(DiskUse(4000, 9000, 20000), health.disk)
    }

    @Test
    fun anAnswerWithoutAProtocolIsNotAWhelkServer() {
        assertNull(ServerModels.parseHealth("""{"name":"x"}"""))
    }

    @Test
    fun aDownServerBecomesADownStateThatKeepsTheErrorAndNoRawText() {
        val state = ServerModels("http://10.0.0.2:8080", "t", transport()).health()
        state as HealthState.Down
        assertFalse(state.answers)
        assertTrue(state.error is AdapterError.Network)
    }

    @Test
    fun aServerThatAnswersHealthzButRefusesAppIsReachable() {
        val state =
            ServerModels(
                "http://10.0.0.2:8080",
                "t",
                transport(
                    "GET 10.0.0.2:8080/app" to HttpReply(401, """{"error":"no"}"""),
                    "GET 10.0.0.2:8080/healthz" to HttpReply(200, """{"status":"ok"}"""),
                ),
            ).health() as HealthState.Down
        assertTrue(state.answers)
        assertEquals(AdapterError.Http(401, "no"), state.error)
    }

    @Test
    fun anOperatorTokenSeesTheModelsAndAMemberTokenDoesNot() {
        val operator =
            ServerModels("http://h", "op", transport("GET h/admin/models" to HttpReply(200, admin))).access()
        assertTrue(operator is ModelsAccess.Operator)
        for (status in listOf(401, 403, 404)) {
            val member =
                ServerModels("http://h", "m", transport("GET h/admin/models" to HttpReply(status, "{}"))).access()
            assertEquals(ModelsAccess.Member, member)
        }
    }

    @Test
    fun theOperatorListShowsVerifiedPulledModelsAndProgress() {
        val models = ServerModels.parseOperatorModels(admin)!!
        assertEquals("acme/tiny", models.activeModel)
        assertEquals(listOf(true, false), models.pulled.map { it.verified })
        assertEquals(15L, models.pulled.first().sizeBytes)
        val pull = models.pulls.single()
        assertTrue(pull.running)
        assertEquals(0.25f, pull.fraction, 0.0001f)
    }

    @Test
    fun theAvailableListDropsRoutes() {
        val body = """{"data":[{"id":"whelk/code"},{"id":"acme/tiny"}]}"""
        assertEquals(listOf("acme/tiny"), ServerModels.parseAvailable(body))
    }

    @Test
    fun aBudgetIsWholeGigabytesOrEmpty() {
        assertEquals("", ServerModels.budgetValue("  "))
        assertEquals("50", ServerModels.budgetValue(" 50 "))
        assertNull(ServerModels.budgetValue("1.5"))
        assertNull(ServerModels.budgetValue("0"))
        assertNull(ServerModels.budgetValue("-3"))
    }

    @Test
    fun theDeletePathKeepsTheSlashAndEncodesEachPart() {
        assertEquals("acme/tiny%20x", ServerModels.encodedPath("acme/tiny x"))
    }

    @Test
    fun switchingWritesTheHostModelSetting() {
        var seen: Triple<String, String, String?>? = null
        ServerModels(
            "http://h",
            "op",
            HttpTransport { method, url, _, body ->
                seen = Triple(method, url, body)
                HttpReply(200, "{}")
            },
        ).switchTo("acme/tiny")
        assertEquals(Triple("POST", "http://h/admin/settings", """{"WHELK_MODEL_HOST_MODEL":"acme/tiny"}"""), seen)
    }

    @Test
    fun aRefusedActionRaisesTheServersOwnSentence() {
        val failure =
            runCatching {
                ServerModels(
                    "http://h",
                    "m",
                    transport("DELETE h/admin/models/a/b" to HttpReply(404, """{"error":"not pulled"}""")),
                ).delete("a/b")
            }.exceptionOrNull() as TransportFailure
        assertEquals(AdapterError.Http(404, "not pulled"), failure.error)
    }

    @Test
    fun anOperatorSeesTheUpdateAndAMemberSeesNone() {
        val answer = """{"current":"2026.10.14","latest":"2026.11.0","available":true,"auto_update":false}"""
        val http = transport("GET 10.0.0.2:8080/admin/update" to HttpReply(200, answer))
        val update = ServerModels("http://10.0.0.2:8080", "op", http).update()!!
        assertEquals(UpdateStatus("2026.11.0", available = true, autoUpdate = false), update)
        val refused = transport("GET 10.0.0.2:8080/admin/update" to HttpReply(401, "{}"))
        assertNull(ServerModels("http://10.0.0.2:8080", "member", refused).update())
        assertNull(ServerModels.parseUpdate("{}"))
    }
}
