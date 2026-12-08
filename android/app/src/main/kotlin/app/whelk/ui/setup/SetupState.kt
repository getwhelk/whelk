package app.whelk.ui.setup

import androidx.annotation.StringRes
import app.whelk.R
import app.whelk.core.adapter.Dialect
import app.whelk.core.storage.ServerKind
import uniffi.whelk_core.SetupApprovals
import uniffi.whelk_core.SetupHub
import uniffi.whelk_core.SetupHubSummary
import uniffi.whelk_core.SetupStep
import uniffi.whelk_core.setupApprovalsRecommended
import uniffi.whelk_core.setupHubFixedAddress
import uniffi.whelk_core.setupHubNeedsAddress
import uniffi.whelk_core.setupHubServerKind
import uniffi.whelk_core.setupHubSummary
import uniffi.whelk_core.setupHubTakesCredential
import uniffi.whelk_core.setupStepAdvance
import uniffi.whelk_core.setupStepCount
import uniffi.whelk_core.setupStepIsFirst
import uniffi.whelk_core.setupStepIsLast
import uniffi.whelk_core.setupStepRetreat
import java.net.URI
import java.net.URISyntaxException

val SetupHub.needsAddress: Boolean
    get() = setupHubNeedsAddress(this)

val SetupHub.serverKind: ServerKind?
    get() = setupHubServerKind(this)?.let { ServerKind.fromWire(it) }

data class SetupState(
    val step: SetupStep = SetupStep.WELCOME,
    val hub: SetupHub? = null,
    val hubAddress: String = "",
    val hubToken: String = "",
    val hubWorkspace: String = "",
    val agentAddress: String = "",
    val approvals: Approvals? = Approvals.of(setupApprovalsRecommended()),
    val defaultModel: String = "general",
    val routing: Routing = Routing.CLASSIFY_ON_DEVICE,
) {
    enum class Approvals(
        val core: SetupApprovals,
        @StringRes val label: Int,
        @StringRes val detail: Int,
    ) {
        EVERY_ACTION(
            SetupApprovals.EVERY_ACTION,
            R.string.setup_approvals_every_action,
            R.string.setup_approvals_every_action_detail,
        ),
        CHANGES_AND_COMMANDS(
            SetupApprovals.CHANGES_AND_COMMANDS,
            R.string.setup_approvals_changes,
            R.string.setup_approvals_changes_detail,
        ),
        READ_ONLY_AUTOMATIC(
            SetupApprovals.READ_ONLY_AUTOMATIC,
            R.string.setup_approvals_workspace,
            R.string.setup_approvals_workspace_detail,
        ),
        ;

        val recommended: Boolean get() = core == setupApprovalsRecommended()

        companion object {
            fun of(core: SetupApprovals): Approvals = entries.first { it.core == core }
        }
    }

    enum class Routing(
        @StringRes val label: Int,
        @StringRes val detail: Int,
    ) {
        CLASSIFY_ON_DEVICE(R.string.setup_routing_classify, R.string.setup_routing_classify_detail),
        ALWAYS_DEFAULT(R.string.setup_routing_default, R.string.setup_routing_default_detail),
    }

    fun preArmed(onDeviceAvailable: Boolean): SetupState =
        if (hub == null && onDeviceAvailable) copy(hub = SetupHub.ON_DEVICE) else this

    val isFirstStep: Boolean get() = setupStepIsFirst(step)
    val isLastStep: Boolean get() = setupStepIsLast(step)

    val finishesFromAnswerStep: Boolean
        get() = step == SetupStep.ANSWER && hub == SetupHub.ON_DEVICE

    val canAdvance: Boolean
        get() =
            when (step) {
                SetupStep.ANSWER -> hub != null && (hub != SetupHub.CLOUD_KEY || credential != null)
                else -> true
            }

    fun advance(): SetupState = copy(step = setupStepAdvance(step))

    fun retreat(): SetupState = copy(step = setupStepRetreat(step))

    val writtenServers: List<WrittenServer>
        get() {
            val hubRows =
                when (hub) {
                    SetupHub.ON_DEVICE, null -> emptyList()
                    else ->
                        writtenServer?.let {
                            listOf(it.copy(name = writtenServerName, apiKey = credential, workspace = workspaceValue))
                        } ?: emptyList()
                }
            return hubRows + listOfNotNull(agentServer)
        }

    private val agentServer: WrittenServer?
        get() {
            val base = normalizedBaseUrl(agentAddress) ?: return null
            return WrittenServer(base, ServerKind.OPENCODE, Dialect.GENERIC, name = R.string.setup_agent_summary)
        }

    val defaultModelId: String?
        get() {
            if (hub?.serverKind != ServerKind.WHELK_DAEMON) return null
            return if (defaultModel == "code") "whelk/code" else "whelk/general"
        }

    val automaticRouting: Boolean get() = routing == Routing.CLASSIFY_ON_DEVICE

    val summary: List<SummaryRow>
        get() = listOf(SummaryRow(R.string.setup_answers, hubSummary, applied = writesServerRow))

    @get:StringRes
    private val writtenServerName: Int
        get() =
            when (hub) {
                SetupHub.PROVIDER_DIRECT -> R.string.setup_direct_summary
                SetupHub.CLOUD_KEY -> R.string.setup_cloud_summary
                else -> R.string.add_server_whelk
            }

    val savesHubRow: Boolean
        get() = hubUrl != null

    private val hubUrl: String?
        get() = writtenServer?.takeIf { it.kind == ServerKind.WHELK_DAEMON }?.baseUrl

    val writtenServer: WrittenServer?
        get() {
            val current = hub ?: return null
            val kind = current.serverKind ?: return null
            val base = setupHubFixedAddress(current) ?: normalizedBaseUrl(hubAddress) ?: return null
            return WrittenServer(base, kind, Dialect.GENERIC)
        }

    val credential: String?
        get() {
            val current = hub ?: return null
            if (!setupHubTakesCredential(current)) return null
            return hubToken.trim().ifEmpty { null }
        }

    private fun normalizedBaseUrl(text: String): String? {
        val trimmed = text.trim().trimEnd('/')
        if (trimmed.isEmpty()) return null
        val absolute = if (trimmed.contains("://")) trimmed else "http://$trimmed"
        val uri =
            try {
                URI(absolute)
            } catch (failure: URISyntaxException) {
                return null
            }
        if (uri.scheme.isNullOrEmpty() || uri.host.isNullOrEmpty()) return null
        return absolute
    }

    data class WrittenServer(
        val baseUrl: String,
        val kind: ServerKind,
        val dialect: Dialect = Dialect.GENERIC,
        @StringRes val name: Int = R.string.add_server_whelk,
        val apiKey: String? = null,
        val workspace: String? = null,
    )

    val workspaceValue: String?
        get() = hubWorkspace.trim().ifEmpty { null }

    val writesServerRow: Boolean
        get() = hub == SetupHub.ON_DEVICE || writtenServers.isNotEmpty()

    data class SummaryRow(
        @StringRes val term: Int,
        val detail: SetupText,
        val applied: Boolean,
    )

    sealed interface SetupText {
        data class Resource(
            @StringRes val id: Int,
        ) : SetupText

        data class Typed(
            val value: String,
        ) : SetupText
    }

    private val typedAddress: String?
        get() = hubAddress.trim().ifEmpty { null }

    private val hubSummary: SetupText
        get() {
            val current = hub ?: return SetupText.Resource(R.string.setup_not_chosen)
            return when (setupHubSummary(current)) {
                SetupHubSummary.ON_DEVICE -> SetupText.Resource(R.string.setup_on_device_summary)
                SetupHubSummary.CLOUD -> SetupText.Resource(R.string.setup_cloud_summary)
                SetupHubSummary.DIRECT -> typedOr(R.string.setup_direct_summary)
                SetupHubSummary.THIS_MACHINE, SetupHubSummary.ADDRESS -> typedOr(R.string.setup_not_set)
            }
        }

    private fun typedOr(
        @StringRes fallback: Int,
    ): SetupText = typedAddress?.let { SetupText.Typed(it) } ?: SetupText.Resource(fallback)

    companion object {
        val WELCOME_STEP = SetupStep.WELCOME
        val ANSWER_STEP = SetupStep.ANSWER
        val REVIEW_STEP = SetupStep.REVIEW
        val STEP_COUNT = setupStepCount().toInt()

        val HUB_CHOICES = listOf(SetupHub.DISCOVERED, SetupHub.MANUAL)

        fun agentAddressReady(text: String): Boolean =
            SetupState(agentAddress = text).writtenServers.any {
                it.kind == ServerKind.OPENCODE
            }
    }
}
