package app.whelk.core.adapter

import uniffi.whelk_core.ApprovalRung
import uniffi.whelk_core.HubSessionAsk
import uniffi.whelk_core.approvalRungWire
import uniffi.whelk_core.hubMessageCall
import uniffi.whelk_core.hubMintCall
import uniffi.whelk_core.partnerGrantCall

internal fun sessionBody(
    workspace: String,
    modelEndpoint: String,
    model: String,
    systemPrompt: String?,
    mcpServers: List<String>,
    policy: ApprovalRung? = null,
): String =
    hubMintCall(
        HubSessionAsk(
            workspace,
            model,
            modelEndpoint,
            systemPrompt,
            policy?.let { approvalRungWire(it) },
            mcpServers,
            emptyList(),
            null,
        ),
        "session",
    ).body!!

internal fun messageBody(
    text: String,
    queueId: String?,
    images: List<String>,
    messageId: String? = queueId,
): String = hubMessageCall("s", text, queueId, messageId, images, 0u).body!!

internal fun partnerGrantBody(
    partner: String,
    allowedModels: List<String>,
    ratePerMin: Int,
    expiresSeconds: Int,
    renewable: Boolean,
): String = partnerGrantCall(partner, allowedModels, ratePerMin.toLong(), expiresSeconds.toLong(), renewable).body!!
