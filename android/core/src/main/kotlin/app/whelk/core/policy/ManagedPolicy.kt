package app.whelk.core.policy

import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.storage.ConversationStore
import uniffi.whelk_core.ManagedPolicy
import uniffi.whelk_core.TeamPolicy
import uniffi.whelk_core.TrustedRoot
import uniffi.whelk_core.decodePolicy
import uniffi.whelk_core.effectiveTeamPolicy
import uniffi.whelk_core.managedPolicyAfter
import uniffi.whelk_core.managedPolicyInForce
import uniffi.whelk_core.managedPolicyRoots
import uniffi.whelk_core.policyRetentionCutoffMs

data class PolicyInForce(
    val effective: TeamPolicy,
    val managed: ManagedPolicy?,
)

fun policyInForce(
    rosterJson: String?,
    storedEnvelope: String?,
    nowSeconds: Long,
    roots: List<TrustedRoot> = managedPolicyRoots(),
): PolicyInForce {
    val managed = managedPolicyInForce(storedEnvelope, nowSeconds, roots)
    return PolicyInForce(effectiveTeamPolicy(rosterJson?.let(::decodePolicy), managed, nowSeconds), managed)
}

suspend fun adoptManagedPolicy(
    storedEnvelope: String?,
    hubs: List<WhelkHubAdapter>,
    nowSeconds: Long,
    roots: List<TrustedRoot> = managedPolicyRoots(),
): String? {
    var held = managedPolicyAfter(storedEnvelope, null, nowSeconds, roots)
    for (hub in hubs) held = managedPolicyAfter(held, hub.enterprisePolicy(), nowSeconds, roots)
    return held
}

suspend fun pruneForRetention(
    policy: TeamPolicy,
    conversations: ConversationStore,
    nowMillis: Long,
): List<String> = policyRetentionCutoffMs(policy, nowMillis)?.let { conversations.pruneBefore(it) }.orEmpty()
