package app.whelk.core.adapter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HubWorkspacesTest {
    @Test
    fun `the listing maps each path and source and keeps the configured one first`() {
        val body =
            """{"workspaces":[{"path":"/srv/whelk","source":"configured"},""" +
                """{"path":"/srv/other","source":"recent"}]}"""
        val parsed = WhelkHubAdapter.parseWorkspaces(body)!!
        assertEquals(
            listOf(
                WhelkHubAdapter.KnownWorkspace("/srv/whelk", "configured"),
                WhelkHubAdapter.KnownWorkspace("/srv/other", "recent"),
            ),
            parsed,
        )
    }

    @Test
    fun `a source left out falls back to recent`() {
        val parsed = WhelkHubAdapter.parseWorkspaces("""{"workspaces":[{"path":"/srv/whelk"}]}""")
        assertEquals(listOf(WhelkHubAdapter.KnownWorkspace("/srv/whelk", "recent")), parsed)
    }

    @Test
    fun `an unreadable list is refused rather than read as empty`() {
        assertNull(WhelkHubAdapter.parseWorkspaces("{}"))
        assertNull(WhelkHubAdapter.parseWorkspaces("""{"workspaces":[{"source":"recent"}]}"""))
    }
}
