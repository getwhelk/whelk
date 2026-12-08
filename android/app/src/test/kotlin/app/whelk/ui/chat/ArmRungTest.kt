package app.whelk.ui.chat

import app.whelk.core.adapter.startingRungFor
import app.whelk.core.storage.ServerKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.ApprovalRung
import uniffi.whelk_core.SetupApprovals
import uniffi.whelk_core.TeamPolicy
import uniffi.whelk_core.approvalRungWire
import uniffi.whelk_core.unmanagedPolicy

class ArmRungTest {
    @Test
    fun `a Whelk Server session sends the picked rung`() {
        ApprovalRung.entries.forEach { rung ->
            assertEquals(rung, rungFor(ServerKind.WHELK_DAEMON, rung, null))
        }
    }

    @Test
    fun `a harness that cannot enforce the ladder is sent no rung`() {
        assertNull(rungFor(ServerKind.ACP_DSH, ApprovalRung.LEAVES_WORKSPACE, null))
    }

    @Test
    fun `a managed ceiling caps the rung a session sends`() {
        val policy =
            TeamPolicy(
                setBy = "acme",
                lockServers = false,
                allowCloud = true,
                connectorAllowlist = null,
                autonomyCeiling = ApprovalRung.WRITES,
            )
        assertEquals(ApprovalRung.WRITES, rungFor(ServerKind.WHELK_DAEMON, ApprovalRung.NETWORK_ONLY, policy))
        assertEquals(ApprovalRung.WRITES, rungFor(ServerKind.WHELK_DAEMON, ApprovalRung.LEAVES_WORKSPACE, policy))
        assertEquals(ApprovalRung.EVERY_ACTION, rungFor(ServerKind.WHELK_DAEMON, ApprovalRung.EVERY_ACTION, policy))
        assertEquals(
            ApprovalRung.NETWORK_ONLY,
            rungFor(ServerKind.WHELK_DAEMON, ApprovalRung.NETWORK_ONLY, unmanagedPolicy()),
        )
    }

    @Test
    fun `an armed session starts at the level setup saved`() {
        assertEquals(ApprovalRung.EVERY_ACTION, startingRungFor(SetupApprovals.EVERY_ACTION))
        assertEquals(ApprovalRung.WRITES, startingRungFor(SetupApprovals.CHANGES_AND_COMMANDS))
        assertEquals(
            ApprovalRung.LEAVES_WORKSPACE,
            startingRungFor(SetupApprovals.READ_ONLY_AUTOMATIC),
        )
    }

    @Test
    fun `no setup choice starts looser than the server's own default`() {
        SetupApprovals.entries.forEach { choice ->
            val start = startingRungFor(choice)
            assertTrue(
                "$choice starts at ${approvalRungWire(start)}",
                start.ordinal <= ApprovalRung.LEAVES_WORKSPACE.ordinal,
            )
        }
    }
}
