package app.whelk.ui.chat

import app.whelk.core.storage.ServerConfig
import app.whelk.core.storage.ServerKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CatalogServerSelectionTest {
    private fun server(
        name: String,
        kind: ServerKind,
    ) = ServerConfig(name = name, baseUrl = "https://$name.example", kind = kind)

    @Test
    fun picksTheWhelkServerEvenWhenAnOpenCodeRowSortsFirst() {
        val servers =
            listOf(
                server("opencode", ServerKind.OPENCODE),
                server("hub", ServerKind.WHELK_DAEMON),
            )
        assertEquals("hub", selectCatalogServer(servers)?.name)
    }

    @Test
    fun anUnarmedConversationSetsTheAccessGrantOnTheCatalogServer() {
        val servers =
            listOf(
                server("opencode", ServerKind.OPENCODE),
                server("hub", ServerKind.WHELK_DAEMON),
            )
        assertEquals("hub", grantServer(null, servers)?.name)
        assertEquals("hub", grantServer("https://hub.example", servers)?.name)
        assertNull(grantServer(null, listOf(server("opencode", ServerKind.OPENCODE))))
    }

    @Test
    fun noWhelkServerMeansNoCatalog() {
        assertNull(selectCatalogServer(listOf(server("opencode", ServerKind.OPENCODE))))
    }
}
