package app.whelk.core.adapter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.ConnectorEgress

class HubConnectorsTest {
    private fun catalog(body: String) = WhelkHubAdapter.parseConnectors(body)

    private fun brought(body: String) = WhelkHubAdapter.parseBroughtConnectors(body)

    @Test
    fun the_whole_catalog_parses() {
        val connectors =
            catalog(
                """
                {"connectors":[
                  {"id":"local-files","display_name":"Local files","badged":false,
                   "enabled":true,"auth":"not_required"},
                  {"id":"fetch","display_name":"Fetch","badged":true,"enabled":false,
                   "auth":"needs_auth"}]}
                """.trimIndent(),
            )
        assertEquals(2, connectors.size)
        assertEquals("local-files", connectors[0].id)
        assertEquals("Local files", connectors[0].displayName)
        assertFalse(connectors[0].badged)
        assertTrue(connectors[0].enabled)
        assertTrue(connectors[1].badged)
        assertFalse(connectors[1].enabled)
    }

    @Test
    fun a_connector_row_carries_what_it_may_reach() {
        val connectors =
            catalog(
                """
                {"connectors":[
                  {"id":"markets","display_name":"Exchange rates","badged":true,
                   "egress":{"policy":"declared","hosts":["api.frankfurter.dev"]}},
                  {"id":"web_fetch","display_name":"Web fetch","badged":true,
                   "egress":{"policy":"caller_named"}},
                  {"id":"local_files","display_name":"Local files","badged":false,
                   "egress":{"policy":"none"}}]}
                """.trimIndent(),
            )
        assertEquals(ConnectorEgress.Declared(listOf("api.frankfurter.dev")), connectors[0].egress)
        assertEquals(ConnectorEgress.CallerNamed, connectors[1].egress)
        assertEquals(ConnectorEgress.NoHost, connectors[2].egress)
    }

    @Test
    fun an_unstated_or_unknown_egress_claims_nothing_and_keeps_the_row() {
        val connectors =
            catalog(
                """
                {"connectors":[
                  {"id":"old","display_name":"Old","badged":false},
                  {"id":"next","display_name":"Next","badged":false,"egress":{"policy":"mesh"}},
                  {"id":"odd","display_name":"Odd","badged":false,"egress":"declared"},
                  {"id":"bare","display_name":"Bare","badged":false,"egress":{"policy":"declared"}}]}
                """.trimIndent(),
            )
        assertEquals(4, connectors.size)
        connectors.forEach { assertEquals(it.id, ConnectorEgress.Unknown, it.egress) }
    }

    @Test
    fun a_connector_missing_its_flags_is_unbadged_and_off() {
        val connectors = catalog("""{"connectors":[{"id":"x","display_name":"X"}]}""")
        assertEquals(1, connectors.size)
        assertFalse(connectors[0].badged)
        assertFalse(connectors[0].enabled)
    }

    @Test
    fun only_a_row_with_no_id_is_dropped() {
        val connectors =
            catalog(
                """
                {"connectors":[
                  {"display_name":"No id"},
                  {"id":"no-name"},
                  "not an object",
                  {"id":"good","display_name":"Good"}]}
                """.trimIndent(),
            )
        assertEquals(2, connectors.size)
        assertEquals("no-name", connectors[0].id)
        assertEquals("no-name", connectors[0].displayName)
        assertEquals("good", connectors[1].id)
    }

    @Test
    fun the_body_is_an_object_with_a_connectors_key() {
        val connectors = catalog("""{"connectors":[{"id":"x","display_name":"X"}]}""")
        assertEquals(1, connectors.size)
        assertEquals("x", connectors[0].id)
        assertTrue(catalog("""{"connectors":[]}""").isEmpty())
        org.junit.Assert.assertThrows(AdapterException::class.java) { catalog("""{}""") }
        org.junit.Assert.assertThrows(AdapterException::class.java) { catalog("""[{"id":"x","display_name":"X"}]""") }
    }

    @Test
    fun a_row_with_no_name_is_kept_under_its_id() {
        val connectors = catalog("""{"connectors":[{"id":"local-files"}]}""")
        assertEquals(1, connectors.size)
        assertEquals("local-files", connectors[0].id)
        assertEquals("local-files", connectors[0].displayName)
    }

    @Test
    fun the_auth_state_is_carried_and_defaults_to_nothing_to_sign_in_to() {
        val connectors =
            catalog(
                """
                {"connectors":[{"id":"a","display_name":"A","auth":"needs_auth"},
                               {"id":"b","display_name":"B"}]}
                """.trimIndent(),
            )
        assertEquals("needs_auth", connectors[0].auth)
        assertEquals("not_required", connectors[1].auth)
    }

    @Test
    fun the_access_grant_is_carried_only_where_the_server_offers_one() {
        val connectors =
            catalog(
                """
                {"connectors":[{"id":"github","display_name":"GitHub","access":"read"},
                               {"id":"weather","display_name":"Weather"}]}
                """.trimIndent(),
            )
        assertEquals("read", connectors[0].access)
        assertEquals(null, connectors[1].access)
    }

    @Test
    fun a_field_that_is_an_object_does_not_cost_the_catalog() {
        val connectors =
            catalog(
                """
                {"connectors":[{"id":"a","display_name":"A","badged":{},"auth":["x"]},
                               {"id":"b","display_name":"B","badged":true}]}
                """.trimIndent(),
            )
        assertEquals(2, connectors.size)
        assertFalse(connectors[0].badged)
        assertEquals("not_required", connectors[0].auth)
        assertTrue(connectors[1].badged)
    }

    @Test
    fun a_brought_field_that_is_an_object_does_not_cost_the_list() {
        val answer =
            brought(
                """
                {"brought":[{"id":"a","transport":"remote","reaches":{"host":"h"}},
                            {"id":"b","transport":"stdio","program":"/n"}]}
                """.trimIndent(),
            )
        assertEquals(2, answer.brought.size)
        assertNull(answer.brought[0].reaches)
        assertEquals("/n", answer.brought[1].program)
    }

    @Test
    fun the_whole_brought_list_parses() {
        val answer =
            brought(
                """
                {"gateway_enabled":true,
                 "brought":[
                   {"id":"notes","transport":"remote","reaches":"notes.example.com",
                    "verified":false,"served":true},
                   {"id":"tickets","transport":"stdio","program":"/usr/bin/tickets",
                    "verified":false,"served":false,
                    "refusal":"An id already taken by a first-party connector."}]}
                """.trimIndent(),
            )
        assertTrue(answer.gatewayEnabled)
        assertEquals(2, answer.brought.size)

        val remote = answer.brought[0]
        assertEquals(WhelkHubAdapter.BroughtConnector.Transport.REMOTE, remote.transport)
        assertEquals("notes.example.com", remote.reaches)
        assertNull(remote.program)

        val stdio = answer.brought[1]
        assertEquals(WhelkHubAdapter.BroughtConnector.Transport.STDIO, stdio.transport)
        assertNull(stdio.reaches)
        assertEquals("/usr/bin/tickets", stdio.program)
        assertFalse(stdio.served)
        assertEquals("An id already taken by a first-party connector.", stdio.refusal)
    }

    @Test
    fun a_brought_row_carries_its_data_boundary() {
        val answer =
            brought(
                """
                {"brought":[{"id":"n","transport":"stdio","program":"p","boundary":"local"},
                            {"id":"m","transport":"remote","reaches":"h","boundary":"cloud"}]}
                """.trimIndent(),
            )
        assertEquals("local", answer.brought[0].boundary)
        assertEquals("cloud", answer.brought[1].boundary)
        val older = brought("""{"brought":[{"id":"x","transport":"remote","reaches":"h"}]}""")
        assertNull(older.brought[0].boundary)
    }

    @Test
    fun an_older_hub_serves_what_it_lists_and_has_no_gateway() {
        val answer = brought("""{"brought":[{"id":"notes","transport":"remote"}]}""")
        assertFalse(answer.gatewayEnabled)
        assertEquals(1, answer.brought.size)
        assertTrue(answer.brought[0].served)
        assertFalse(answer.brought[0].verified)
    }

    @Test
    fun a_transport_this_build_does_not_know_costs_only_its_own_row() {
        val answer =
            brought(
                """
                {"brought":[{"id":"a","transport":"carrier-pigeon"},
                            {"id":"b","transport":"remote","reaches":"h"}]}
                """.trimIndent(),
            )
        assertEquals(2, answer.brought.size)
        assertEquals(WhelkHubAdapter.BroughtConnector.Transport.UNKNOWN, answer.brought[0].transport)
        assertEquals(WhelkHubAdapter.BroughtConnector.Transport.REMOTE, answer.brought[1].transport)
    }

    @Test
    fun two_entries_with_one_id_are_both_kept() {
        val answer =
            brought(
                """
                {"brought":[{"id":"notes","transport":"remote","reaches":"h","served":true},
                            {"id":"notes","transport":"stdio","program":"/n","served":false,
                             "refusal":"An id an earlier entry already took."}]}
                """.trimIndent(),
            )
        assertEquals(2, answer.brought.size)
        assertEquals("notes", answer.brought[0].id)
        assertEquals("notes", answer.brought[1].id)
    }

    @Test
    fun a_body_with_no_brought_key_is_an_empty_list() {
        val answer = brought("""{"gateway_enabled":false}""")
        assertFalse(answer.gatewayEnabled)
        assertTrue(answer.brought.isEmpty())
    }

    @Test
    fun a_sessionless_catalog_body_decodes() {
        val connectors =
            catalog(
                """
                {"connectors":[
                  {"id":"fetch","display_name":"Fetch","badged":true,"cost_micros":9000}]}
                """.trimIndent(),
            )

        assertEquals(1, connectors.size)
        assertEquals("fetch", connectors[0].id)
        assertFalse("no session means nothing is on", connectors[0].enabled)
        assertEquals("not_required", connectors[0].auth)
        assertEquals(9000L, connectors[0].costMicros)
    }

    @Test
    fun a_quoted_price_fails_the_catalog_the_way_apple_fails_it() {
        val body =
            """
            {"connectors":[
              {"id":"fetch","display_name":"Fetch","badged":true,"cost_micros":"9000"}]}
            """.trimIndent()

        var raised = false
        try {
            catalog(body)
        } catch (_: AdapterException) {
            raised = true
        }
        assertTrue("a quoted price must not read as a number", raised)
    }
}
