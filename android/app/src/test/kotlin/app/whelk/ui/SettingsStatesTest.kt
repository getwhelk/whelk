package app.whelk.ui

import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.LinkSettingsSection

class SettingsStatesTest {
    @Test
    fun `each settings deep link opens its category`() {
        assertEquals(SettingsCategory.WHELK_SERVER, LinkSettingsSection.SERVER.toCategory())
        assertEquals(SettingsCategory.DEVICES, LinkSettingsSection.SYNC.toCategory())
        assertEquals(SettingsCategory.APPEARANCE, LinkSettingsSection.APPEARANCE.toCategory())
        assertEquals(SettingsCategory.DATA_PRIVACY, LinkSettingsSection.PRIVACY.toCategory())
    }

    @Test
    fun `a seeded endpoint shows in the one Servers list and the add action is present`() {
        val endpoint =
            ServerConfig(
                name = "Studio",
                baseUrl = "http://127.0.0.1:1234",
                kind = ServerKind.OPENAI_COMPAT,
            )

        val state = settingsServersState(servers = listOf(endpoint), canEditServers = true)

        assertEquals(
            "the one Servers list holds the seeded endpoint",
            listOf(endpoint),
            state.ownServers,
        )
        assertTrue("no shared roster, so no Shared by section", state.sharedRosters.isEmpty())
        assertTrue("the person can add a server, so the Add a server action shows", state.canAddServer)
    }

    @Test
    fun `a locked shared roster shows a Shared by section and hides the add action`() {
        val shared =
            ServerConfig(
                name = "Acme hub",
                baseUrl = "http://10.0.0.2:8080",
                kind = ServerKind.WHELK_DAEMON,
                sharedFrom = "Acme",
            )

        val state = settingsServersState(servers = listOf(shared), canEditServers = false)

        assertTrue("a shared server never shows in the person's own list", state.ownServers.isEmpty())
        assertEquals("one Shared by section, for the one team", 1, state.sharedRosters.size)
        assertEquals("the section names the team", "Acme", state.sharedRosters[0].team)
        assertEquals(
            "the section holds the shared server row",
            listOf(shared),
            state.sharedRosters[0].servers,
        )
        assertFalse("the roster is locked, so the Add a server action is gone", state.canAddServer)
    }

    @Test
    fun `own servers and shared servers split into the list and the team sections`() {
        val mine =
            ServerConfig(name = "Mine", baseUrl = "http://127.0.0.1:1234", kind = ServerKind.OPENAI_COMPAT)
        val fromAcme =
            ServerConfig(
                name = "Acme hub",
                baseUrl = "http://10.0.0.2:8080",
                kind = ServerKind.WHELK_DAEMON,
                sharedFrom = "Acme",
            )
        val fromBravo =
            ServerConfig(
                name = "Bravo hub",
                baseUrl = "http://10.0.0.3:8080",
                kind = ServerKind.WHELK_DAEMON,
                sharedFrom = "Bravo",
            )

        val state =
            settingsServersState(
                servers = listOf(mine, fromBravo, fromAcme),
                canEditServers = true,
            )

        assertEquals("only the person's own server lands in the one list", listOf(mine), state.ownServers)
        assertEquals(
            "each team gets one section, sorted by team name",
            listOf("Acme", "Bravo"),
            state.sharedRosters.map { it.team },
        )
    }
}
