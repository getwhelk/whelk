package app.whelk.core.adapter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class HubPluginsTest {
    private fun catalog(body: String) = WhelkHubAdapter.parsePluginCatalog(body)

    @Test
    fun the_whole_catalog_parses() {
        val plugins =
            catalog(
                """
                {"plugins":[
                  {"id":"weather","name":"Weather","summary":"Today and the week ahead",
                   "description":"A forecast for a place you name.","category":"data",
                   "publisher":"Whelk","homepage":"https://getwhelk.com","icon":null,
                   "boundary":"cloud","private":false,"tier":"verified","license":"apache",
                   "paid":false,"egress":{"policy":"declared","hosts":["api.weather.test"]},
                   "reaches":["api.weather.test"],"installed":true,"enabled":true,"approved":true},
                  {"id":"tickets","name":"Tickets","summary":"Your queue","description":"",
                   "category":"work","publisher":"Acme","homepage":null,"icon":null,
                   "boundary":"your_network","private":true,"tier":"community","license":"bsl",
                   "paid":false,"egress":null,"reaches":null,"installed":false,"enabled":false,
                   "approved":false}]}
                """.trimIndent(),
            )
        assertEquals(2, plugins.size)

        val weather = plugins[0]
        assertEquals("weather", weather.id)
        assertEquals("Weather", weather.name)
        assertEquals("Today and the week ahead", weather.summary)
        assertEquals("cloud", weather.boundary)
        assertEquals("verified", weather.tier)
        assertEquals("apache", weather.license)
        assertFalse(weather.paid)
        assertEquals(listOf("api.weather.test"), weather.reaches)
        assertTrue(weather.installed)
        assertTrue(weather.enabled)
        assertTrue(weather.approved)

        val tickets = plugins[1]
        assertEquals("your_network", tickets.boundary)
        assertTrue(tickets.isPrivate)
        assertEquals("community", tickets.tier)
        assertEquals("bsl", tickets.license)
        assertNull(tickets.reaches)
        assertFalse(tickets.installed)
    }

    @Test
    fun a_paid_enterprise_row_carries_its_flags() {
        val plugins =
            catalog(
                """
                {"plugins":[
                  {"id":"vault","name":"Vault","summary":"Secrets","description":"",
                   "category":"security","publisher":"Whelk","homepage":null,"icon":null,
                   "boundary":"local","private":true,"tier":"verified","license":"enterprise",
                   "paid":true,"egress":null,"reaches":[],"installed":false,"enabled":false,
                   "approved":false}]}
                """.trimIndent(),
            )
        assertEquals(1, plugins.size)
        assertTrue(plugins[0].paid)
        assertEquals("enterprise", plugins[0].license)
        assertEquals("local", plugins[0].boundary)
        assertTrue(plugins[0].reaches!!.isEmpty())
    }

    @Test
    fun a_row_with_no_name_is_kept_under_its_id() {
        val plugins = catalog("""{"plugins":[{"id":"bare"}]}""")
        assertEquals(1, plugins.size)
        assertEquals("bare", plugins[0].id)
        assertEquals("bare", plugins[0].name)
        assertEquals("", plugins[0].boundary)
        assertFalse(plugins[0].installed)
    }

    @Test
    fun a_field_this_build_does_not_know_does_not_cost_the_catalog() {
        val plugins =
            catalog(
                """
                {"plugins":[{"id":"next","name":"Next","boundary":"cloud","teaser":"soon"}]}
                """.trimIndent(),
            )
        assertEquals(1, plugins.size)
        assertEquals("cloud", plugins[0].boundary)
    }

    @Test
    fun the_body_is_an_object_with_a_plugins_key() {
        assertTrue(catalog("""{"plugins":[]}""").isEmpty())
        assertTrue(catalog("""{}""").isEmpty())
        assertThrows(AdapterException::class.java) { catalog("""[{"id":"x"}]""") }
        assertThrows(AdapterException::class.java) { catalog("""{"plugins":"x"}""") }
    }

    @Test
    fun a_row_with_no_id_fails_the_catalog() {
        assertThrows(AdapterException::class.java) {
            catalog("""{"plugins":[{"name":"No id"}]}""")
        }
    }
}
