package app.whelk.ui.chat

import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.event.ErrorReason
import java.io.IOException
import java.net.ConnectException
import java.net.SocketTimeoutException
import java.net.UnknownHostException

internal data class ArmFailureCopy(
    val resource: Int,
    val reason: ErrorReason,
    val arguments: List<Any> = emptyList(),
    val reasonArguments: Map<String, String> = emptyMap(),
) {
    companion object {
        fun of(
            failure: Throwable,
            address: String,
        ): ArmFailureCopy =
            when (failure) {
                is ConnectException ->
                    ArmFailureCopy(
                        app.whelk.core.R.string.agent_refused,
                        ErrorReason.AGENT_REFUSED,
                        listOf(address),
                        mapOf("address" to address),
                    )

                is UnknownHostException ->
                    ArmFailureCopy(
                        app.whelk.core.R.string.agent_unknown_host,
                        ErrorReason.AGENT_UNKNOWN_HOST,
                        listOf(address),
                        mapOf("address" to address),
                    )

                is SocketTimeoutException ->
                    ArmFailureCopy(
                        app.whelk.core.R.string.agent_timed_out,
                        ErrorReason.AGENT_TIMED_OUT,
                        listOf(address, WhelkHubAdapter.MINT_TIMEOUT_SECONDS),
                        mapOf(
                            "address" to address,
                            "seconds" to WhelkHubAdapter.MINT_TIMEOUT_SECONDS.toString(),
                        ),
                    )

                is IOException ->
                    ArmFailureCopy(app.whelk.core.R.string.error_network_other, ErrorReason.SERVER_UNREACHABLE)

                else -> ARM_FAILED
            }

        private val ARM_FAILED =
            ArmFailureCopy(app.whelk.core.R.string.agent_arm_failed, ErrorReason.AGENT_ANSWERED_WITHOUT_SESSION)
    }
}
