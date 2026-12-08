package app.whelk.core.policy

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.whelk_core.TeamPolicy
import uniffi.whelk_core.decodePolicy
import uniffi.whelk_core.encodePolicy
import uniffi.whelk_core.policyAllowsServerKind
import uniffi.whelk_core.unmanagedPolicy

class TeamPolicyTest {
    @Test
    fun `an unmanaged install allows what it likes`() {
        val policy = unmanagedPolicy()
        assertFalse(policy.lockServers)
        assertTrue(policyAllowsServerKind(policy, "anthropic"))
    }

    @Test
    fun `a policy that turns off cloud refuses a cloud kind and keeps the rest`() {
        val policy =
            TeamPolicy(
                setBy = "Whelk",
                lockServers = false,
                allowCloud = false,
                connectorAllowlist = null,
            )
        assertFalse(policyAllowsServerKind(policy, "anthropic"))
        assertTrue(policyAllowsServerKind(policy, "openai_compat"))
    }

    @Test
    fun `a policy survives the round trip a pairing code puts it through`() {
        val policy =
            TeamPolicy(
                setBy = "Whelk",
                lockServers = true,
                allowCloud = false,
                connectorAllowlist = listOf("github"),
            )
        val read = decodePolicy(encodePolicy(policy))
        assertTrue(read.lockServers)
        assertFalse(read.allowCloud)
    }

    @Test
    fun `unreadable text fails open rather than locking somebody out`() {
        val policy = decodePolicy("not json")
        assertFalse(policy.lockServers)
        assertTrue(policyAllowsServerKind(policy, "anthropic"))
    }
}
