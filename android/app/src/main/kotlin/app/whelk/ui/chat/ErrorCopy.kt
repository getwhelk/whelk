package app.whelk.ui.chat

import android.content.res.Resources
import app.whelk.R
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.SessionError
import java.text.DateFormat
import java.util.Date

fun SessionError.displayMessage(resources: Resources): String =
    messageKey?.let { reason -> sentence(resources, reason, messageArgs ?: emptyMap()) } ?: message

private fun sentence(
    resources: Resources,
    reason: ErrorReason,
    args: Map<String, String>,
): String? {
    fun arg(name: String) = args[name]

    return when (reason) {
        ErrorReason.INVALID_BASE_URL -> resources.getString(R.string.reason_invalid_base_url)
        ErrorReason.API_KEY_REJECTED -> resources.getString(R.string.reason_api_key_rejected)
        ErrorReason.SEAT_REQUIRED -> resources.getString(R.string.reason_seat_required)

        ErrorReason.SERVER_ANSWER_UNREADABLE ->
            resources.getString(app.whelk.core.R.string.error_server_answer_unreadable)
        ErrorReason.NO_CHAT_ENDPOINT -> resources.getString(R.string.reason_no_chat_endpoint)
        ErrorReason.SERVER_ERROR_STATUS ->
            arg("status")?.let { resources.getString(R.string.reason_server_error_status, it) }

        ErrorReason.MODEL_SLOW_TO_RESPOND -> resources.getString(R.string.reason_model_slow_to_respond)
        ErrorReason.CONNECTION_DROPPED -> resources.getString(R.string.reason_connection_dropped)
        ErrorReason.ANSWER_GONE -> resources.getString(R.string.reason_answer_gone)
        ErrorReason.UPSTREAM_RETRYING -> {
            val seconds = arg("seconds")
            val attempt = arg("attempt")
            val attempts = arg("attempts")
            if (seconds == null || attempt == null || attempts == null) {
                null
            } else {
                resources.getString(R.string.reason_upstream_retrying, seconds, attempt, attempts)
            }
        }
        ErrorReason.TRANSPORT_SECURITY_BLOCKED ->
            resources.getString(R.string.reason_transport_security_blocked)

        ErrorReason.SERVER_UNREACHABLE -> resources.getString(R.string.reason_server_unreachable)
        ErrorReason.NOT_A_CHAT_STREAM -> resources.getString(R.string.reason_not_a_chat_stream)
        ErrorReason.FRAME_TOO_LARGE ->
            arg("megabytes")?.let { resources.getString(R.string.reason_frame_too_large, it) }

        ErrorReason.NO_NETWORK_PATH -> resources.getString(R.string.reason_no_network_path)
        ErrorReason.CLEARTEXT_TO_PUBLIC_HOST ->
            resources.getString(R.string.reason_cleartext_to_public_host)

        ErrorReason.AMBIGUOUS_HOST_LITERAL ->
            resources.getString(R.string.reason_ambiguous_host_literal)

        ErrorReason.AGENT_REFUSED ->
            arg("address")?.let { resources.getString(R.string.reason_agent_refused, it) }

        ErrorReason.AGENT_UNKNOWN_HOST ->
            arg("address")?.let { resources.getString(R.string.reason_agent_unknown_host, it) }

        ErrorReason.AGENT_TIMED_OUT -> {
            val address = arg("address")
            val seconds = arg("seconds")
            if (address == null || seconds == null) {
                null
            } else {
                resources.getString(R.string.reason_agent_timed_out, address, seconds)
            }
        }

        ErrorReason.AGENT_NO_NETWORK ->
            arg("address")?.let { resources.getString(R.string.reason_agent_no_network, it) }

        ErrorReason.PROTOCOL_HUB_UNKNOWN_VERSION ->
            arg("address")?.let {
                resources.getString(R.string.reason_protocol_hub_unknown_version, it)
            }

        ErrorReason.PROTOCOL_HUB_BEHIND -> protocolSentence(resources, args, R.string.reason_protocol_hub_behind)
        ErrorReason.PROTOCOL_CLIENT_BEHIND ->
            protocolSentence(resources, args, R.string.reason_protocol_client_behind)

        ErrorReason.RATE_LIMITED -> resources.getString(R.string.reason_rate_limited)
        ErrorReason.RATE_LIMITED_UNTIL -> {
            val epoch = arg("resets_at")?.toLongOrNull()
            epoch?.let {
                val time = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(it * 1000))
                resources.getString(R.string.reason_rate_limited_until, time)
            }
        }

        ErrorReason.TURN_CUT_OFF -> resources.getString(R.string.reason_turn_cut_off)
        ErrorReason.TURN_NEVER_STARTED -> resources.getString(R.string.reason_turn_never_started)
        ErrorReason.STREAM_UNREADABLE -> resources.getString(R.string.reason_stream_unreadable)
        ErrorReason.ON_DEVICE_INTERRUPTED -> resources.getString(R.string.reason_on_device_interrupted)
        ErrorReason.ON_DEVICE_UNAVAILABLE -> resources.getString(R.string.reason_on_device_unavailable)
        ErrorReason.NO_SERVER -> resources.getString(app.whelk.core.R.string.unroutable_no_server)
        ErrorReason.NO_MODEL_KNOWN ->
            arg("server")?.let {
                resources.getString(app.whelk.core.R.string.unroutable_no_model_known, it)
            }
        ErrorReason.ON_DEVICE_NOT_DOWNLOADED ->
            resources.getString(app.whelk.core.R.string.unroutable_on_device_not_downloaded)

        ErrorReason.ON_DEVICE_TOO_LONG ->
            resources.getString(app.whelk.core.R.string.unroutable_on_device_too_long)

        ErrorReason.AGENT_REPORTED_ERROR -> resources.getString(R.string.reason_agent_reported_error)
        ErrorReason.AGENT_SERVER_REPORTED_ERROR ->
            resources.getString(R.string.reason_agent_server_reported_error)

        ErrorReason.CLOUD_MODEL_REPORTED_ERROR ->
            resources.getString(R.string.reason_cloud_model_reported_error)

        ErrorReason.AGENT_ANSWERED_WITHOUT_SESSION ->
            resources.getString(app.whelk.core.R.string.agent_arm_failed)

        ErrorReason.SERVER_FAILED_UNCLASSIFIED ->
            resources.getString(app.whelk.core.R.string.error_unclassified)

        ErrorReason.CLOUD_FAILED_UNCLASSIFIED ->
            resources.getString(app.whelk.core.R.string.error_unclassified_cloud)

        ErrorReason.AGENT_FAILED_UNCLASSIFIED ->
            resources.getString(app.whelk.core.R.string.error_unclassified_agent)

        ErrorReason.SERVER_SAID -> arg("said")

        ErrorReason.ARMED_TAIL_STOPPED ->
            when (arg("reason")) {
                "hub_unreachable" ->
                    resources.getString(R.string.reason_armed_tail_stopped_hub_unreachable)
                "writes_failing" ->
                    resources.getString(R.string.reason_armed_tail_stopped_writes_failing)
                "undecodable_frame" ->
                    resources.getString(R.string.reason_armed_tail_stopped_undecodable_frame)
                else -> null
            }

        ErrorReason.AGENT_SEND_FAILED -> resources.getString(app.whelk.core.R.string.agent_send_failed)
        ErrorReason.AGENT_ANSWER_FAILED -> resources.getString(app.whelk.core.R.string.agent_answer_failed)
        ErrorReason.AGENT_MISSING_BACKEND -> resources.getString(app.whelk.core.R.string.agent_missing_backend)
        ErrorReason.RECORD_WRITE_REFUSED -> resources.getString(R.string.record_write_refused)
        ErrorReason.SSH_UNREACHABLE -> resources.getString(R.string.reason_ssh_unreachable)
        ErrorReason.SSH_KEY_REJECTED -> resources.getString(R.string.reason_ssh_key_rejected)
        ErrorReason.SSH_HOST_KEY_CHANGED -> resources.getString(R.string.reason_ssh_host_key_changed)
        ErrorReason.PI_LAUNCH_FAILED -> resources.getString(R.string.reason_pi_launch_failed)
        ErrorReason.SSH_CONNECTION_DROPPED -> resources.getString(R.string.reason_ssh_connection_dropped)
        ErrorReason.CONNECTOR_OFF ->
            arg("name")?.let { resources.getString(R.string.reason_connector_off, it) }
        ErrorReason.UNKNOWN -> null
    }
}

private fun protocolSentence(
    resources: Resources,
    args: Map<String, String>,
    resource: Int,
): String? {
    val address = args["address"]
    val hub = args["hub"]
    val client = args["client"]
    return if (address == null || hub == null || client == null) {
        null
    } else {
        resources.getString(resource, address, hub, client)
    }
}
