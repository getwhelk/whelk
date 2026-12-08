package app.whelk.ui.setup

import app.whelk.core.adapter.Dialect
import app.whelk.core.storage.ServerKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.SetupHub
import uniffi.whelk_core.setupHubFixedAddress

class SetupApplyTest {
    @Test
    fun `a typed whelk server becomes one row with its token, workspace and a wake`() {
        val state =
            SetupState(
                hub = SetupHub.MANUAL,
                hubAddress = "mac-studio.local:41235",
                hubToken = "  secret-token  ",
                hubWorkspace = "/home/dg/src/thing",
            )
        val planned = SetupApply.rows(state)
        assertEquals(1, planned.size)
        val (row, apiKey, wantsWake) = planned.single()
        assertEquals(ServerKind.WHELK_DAEMON, row.kind)
        assertEquals("a Whelk Server speaks one wire", Dialect.GENERIC, row.dialect)
        assertEquals("http://mac-studio.local:41235", row.baseUrl)
        assertEquals("/home/dg/src/thing", row.workspace)
        assertEquals("the token is trimmed and kept apart from the row", "secret-token", apiKey)
        assertTrue("a hub row is what a wake registration has to reach", wantsWake)
        assertEquals("the chosen default is written by route name", "whelk/general", row.defaultModel)
    }

    @Test
    fun `a Code default is written to the Whelk Server row`() {
        val state =
            SetupState(
                hub = SetupHub.MANUAL,
                hubAddress = "mac-studio.local:41235",
                defaultModel = "code",
            )
        assertEquals(
            "whelk/code",
            SetupApply
                .rows(state)
                .single()
                .row.defaultModel,
        )
    }

    @Test
    fun `the direct runtime is one chat row at the typed address, no wake and no workspace`() {
        val state =
            SetupState(
                hub = SetupHub.PROVIDER_DIRECT,
                hubAddress = "http://localhost:1234",
                hubToken = "sk-abc",
            )
        val planned = SetupApply.rows(state)
        assertEquals(1, planned.size)
        val (row, apiKey, wantsWake) = planned.single()
        assertEquals(ServerKind.OPENAI_COMPAT, row.kind)
        assertEquals("http://localhost:1234", row.baseUrl)
        assertEquals(null, row.workspace)
        assertEquals("sk-abc", apiKey)
        assertEquals("a provider's models are its own, so no Whelk route is written", null, row.defaultModel)
        assertFalse(wantsWake)
    }

    @Test
    fun `the cloud key is one Anthropic chat row with no wake`() {
        val state = SetupState(hub = SetupHub.CLOUD_KEY, hubToken = "sk-ant")
        val planned = SetupApply.rows(state)
        assertEquals(1, planned.size)
        val (row, apiKey, wantsWake) = planned.single()
        assertEquals(ServerKind.ANTHROPIC, row.kind)
        assertEquals(setupHubFixedAddress(SetupHub.CLOUD_KEY), row.baseUrl)
        assertEquals("sk-ant", apiKey)
        assertEquals(null, row.defaultModel)
        assertFalse(wantsWake)
    }

    @Test
    fun `finishing with nothing written plans nothing`() {
        assertEquals(emptyList<SetupApply.PlannedRow>(), SetupApply.rows(SetupState()))
        assertEquals(emptyList<SetupApply.PlannedRow>(), SetupApply.rows(SetupState(hub = SetupHub.ON_DEVICE)))
        assertEquals(
            emptyList<SetupApply.PlannedRow>(),
            SetupApply.rows(SetupState(hub = SetupHub.MANUAL, hubAddress = "not an address at all ::")),
        )
    }
}
