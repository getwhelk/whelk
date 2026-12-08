package app.whelk.models

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ConnectorSetupTest {
    private val list =
        """{"connectors":[{"id":"web_search","display_name":"Web search","badged":true,"flow":"settings",
        |"checkable":true,"state":"needs_setup","reason":"No key","needs_node":false,"guide":["Get a key"],
        |"fields":[{"setting":"KEY","label":"Key","secret":true,"placeholder":"","choices":[],"set":true}]}],
        |"node_present":false}
        """.trimMargin()

    private fun transport(sent: MutableList<String>): HttpTransport =
        HttpTransport { method, url, _, body ->
            sent += "$method ${url.substringAfter("8080/")} ${body.orEmpty()}".trim()
            when {
                url.endsWith("/admin/connectors") -> HttpReply(200, list)
                url.endsWith("/admin/mcp/servers") && method == "GET" ->
                    HttpReply(
                        200,
                        """{"servers":[{"id":"a","url":"http://x","seats":true,"has_bearer":false,"healthy":false,"problem":"down"}]}""",
                    )
                else -> HttpReply(200, "{}")
            }
        }

    @Test
    fun parsesConnectorsAndFields() {
        val parsed = ConnectorSetupParser.parseList(list)!!
        assertEquals(false, parsed.nodePresent)
        val connector = parsed.connectors.single()
        assertTrue(connector.badged && connector.checkable)
        assertTrue(connector.fields.single().isSet)
        assertEquals(listOf("Get a key"), connector.guide)
    }

    @Test
    fun operatorGetsSetupAndMcpRows() {
        val access = ServerModels("http://10.0.0.2:8080", "t", transport(mutableListOf())).setupAccess()
        access as SetupAccess.Operator
        assertEquals("down", access.mcp.single().problem)
    }

    @Test
    fun aMemberIsReadOnly() {
        val denied = HttpTransport { _, _, _, _ -> HttpReply(401, "{}") }
        assertEquals(SetupAccess.Member, ServerModels("http://10.0.0.2:8080", "t", denied).setupAccess())
    }

    @Test
    fun addAndRemoveUseTheMcpRoutes() {
        val sent = mutableListOf<String>()
        val client = ServerModels("http://10.0.0.2:8080", "t", transport(sent))
        client.addMcpServer("a", "http://x", "", true)
        client.removeMcpServer("a")
        assertEquals("""POST admin/mcp/servers {"id":"a","url":"http://x","seats":true}""", sent[0])
        assertTrue(sent[1].startsWith("DELETE"))
    }

    @Test
    fun parsesMemoryEntriesWithLineage() {
        val body =
            """{"entries":[{"id":2,"text":"child","tags":[],"parent_id":1,"created_at":1760000100},
            |{"id":1,"text":"root","tags":["note"],"created_at":1760000000}]}
            """.trimMargin()
        val entries = ConnectorSetupParser.parseMemory(body)!!
        assertEquals(2, entries.size)
        assertEquals(2L, entries[0].id)
        assertEquals(1L, entries[0].parentId)
        assertEquals(listOf("note"), entries[1].tags)
        assertEquals(null, entries[1].parentId)
    }

    @Test
    fun memoryListAndForgetUseTheAdminRoutes() {
        val sent = mutableListOf<String>()
        val memory =
            HttpTransport { method, url, _, body ->
                sent += "$method ${url.substringAfter("8080/")} ${body.orEmpty()}".trim()
                when {
                    url.endsWith("/admin/connectors/memory/entries") ->
                        HttpReply(200, """{"entries":[{"id":1,"text":"root","tags":[]}]}""")
                    url.contains("/admin/connectors/memory/entries/") && method == "DELETE" ->
                        HttpReply(200, """{"removed":[1,2]}""")
                    else -> HttpReply(200, "{}")
                }
            }
        val client = ServerModels("http://10.0.0.2:8080", "t", memory)
        assertEquals(1, client.memoryEntries().size)
        assertEquals(listOf(1L, 2L), client.forgetMemory(1))
        assertEquals("GET admin/connectors/memory/entries", sent[0])
        assertTrue(sent[1].startsWith("DELETE admin/connectors/memory/entries/1"))
    }

    @Test
    fun parsesBrainEpisodesWithLabel() {
        val body =
            """{"episodes":[{"uuid":"3f2a9c1d","text":"The release train cuts on the 1st.","label":"open"},
            |{"uuid":"0badc0de","text":"Payroll moves to Gusto in Q4.","label":"finance"}]}
            """.trimMargin()
        val episodes = ConnectorSetupParser.parseBrainEpisodes(body)!!
        assertEquals(2, episodes.size)
        assertEquals("3f2a9c1d", episodes[0].uuid)
        assertEquals("The release train cuts on the 1st.", episodes[0].text)
        assertEquals("open", episodes[0].label)
        assertEquals("0badc0de", episodes[1].uuid)
    }

    @Test
    fun brainListAndForgetUseTheAdminRoutes() {
        val sent = mutableListOf<String>()
        val brain =
            HttpTransport { method, url, _, body ->
                sent += "$method ${url.substringAfter("8080/")} ${body.orEmpty()}".trim()
                when {
                    url.endsWith("/admin/connectors/brain/episodes") ->
                        HttpReply(200, """{"episodes":[{"uuid":"3f2a9c1d","text":"root","label":"open"}]}""")
                    url.contains("/admin/connectors/brain/episodes/") && method == "DELETE" ->
                        HttpReply(200, """{"message":"Forgot the memory for everyone."}""")
                    else -> HttpReply(200, "{}")
                }
            }
        val client = ServerModels("http://10.0.0.2:8080", "t", brain)
        assertEquals(1, client.brainEpisodes().size)
        assertEquals("Forgot the memory for everyone.", client.forgetBrainEpisode("3f2a9c1d"))
        assertEquals("GET admin/connectors/brain/episodes", sent[0])
        assertTrue(sent[1].startsWith("DELETE admin/connectors/brain/episodes/3f2a9c1d"))
    }

    @Test
    fun parseStyleProfileReadsTheFields() {
        val view =
            ConnectorSetupParser.parseStyleProfile(
                """{"enabled":true,"profile":"Warm and brief.","built_at":"2026-11-04T00:00:00Z","sample_size":40,"edited":false}""",
            )!!
        assertTrue(view.enabled)
        assertEquals("Warm and brief.", view.profile)
        assertEquals("2026-11-04T00:00:00Z", view.builtAt)
        assertEquals(40L, view.sampleSize)
        assertEquals(false, view.edited)
    }

    @Test
    fun parseStyleProfileReadsAnOffServer() {
        val view = ConnectorSetupParser.parseStyleProfile("""{"enabled":false}""")!!
        assertEquals(false, view.enabled)
        assertEquals(null, view.profile)
        assertEquals(0L, view.sampleSize)
    }

    @Test
    fun styleProfileReadEditRebuildAndDeleteUseTheAdminRoutes() {
        val sent = mutableListOf<String>()
        val style =
            HttpTransport { method, url, _, body ->
                sent += "$method ${url.substringAfter("8080/")} ${body.orEmpty()}".trim()
                when {
                    url.endsWith("/admin/connectors/style-profile/rebuild") ->
                        HttpReply(200, """{"built":40}""")
                    url.endsWith("/admin/connectors/style-profile") && method == "GET" ->
                        HttpReply(200, """{"enabled":true,"profile":"Warm.","sample_size":40,"edited":false}""")
                    else -> HttpReply(200, "{}")
                }
            }
        val client = ServerModels("http://10.0.0.2:8080", "t", style)
        assertEquals(40L, client.styleProfile().sampleSize)
        client.writeStyleProfile("Edited guidance.")
        assertEquals(40L, client.rebuildStyleProfile())
        client.deleteStyleProfile()
        assertEquals("GET admin/connectors/style-profile", sent[0])
        assertTrue(sent[1].startsWith("POST admin/connectors/style-profile "))
        assertTrue(sent[1].contains("Edited guidance."))
        assertEquals("POST admin/connectors/style-profile/rebuild", sent[2].trim())
        assertEquals("DELETE admin/connectors/style-profile", sent[3].trim())
    }
}
