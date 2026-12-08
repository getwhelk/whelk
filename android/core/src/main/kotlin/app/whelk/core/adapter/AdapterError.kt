package app.whelk.core.adapter

import android.content.Context
import app.whelk.core.R
import app.whelk.core.event.ErrorCode
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.SessionError
import app.whelk.core.event.WhelkJson
import uniffi.whelk_core.ChatFailure
import uniffi.whelk_core.ClientFailure
import uniffi.whelk_core.TransportFailure
import uniffi.whelk_core.UnreachableCause
import uniffi.whelk_core.clientFailureErrorJson
import uniffi.whelk_core.serverSentenceIn
import java.text.DateFormat
import java.util.Date

sealed interface AdapterError {
    data class InvalidBaseUrl(
        val raw: String,
    ) : AdapterError

    data class Http(
        val status: Int,
        val serverMessage: String? = null,
    ) : AdapterError

    data class Network(
        val kind: Kind,
        val detail: String,
    ) : AdapterError

    data object NotSpeakingSse : AdapterError

    data object ServerAnswerUnreadable : AdapterError

    data class ConnectivityTimeout(
        val seconds: Int,
    ) : AdapterError

    data object CleartextToPublicHost : AdapterError

    data object AmbiguousHostLiteral : AdapterError

    data class ProtocolMismatch(
        val address: String,
        val hub: Int?,
        val client: Int,
    ) : AdapterError

    data class ServerRefused(
        val said: String,
    ) : AdapterError

    data class RateLimited(
        val resetsAtEpochSeconds: Long?,
    ) : AdapterError

    data class Classified(
        val error: SessionError,
    ) : AdapterError

    data class AgentUnreachable(
        val address: String,
        val seconds: Int,
        val cause: Cause,
    ) : AdapterError {
        enum class Cause {
            REFUSED,

            UNKNOWN_HOST,

            TIMED_OUT,

            NO_NETWORK,
        }
    }

    enum class Kind {
        TIMED_OUT,
        CONNECTION_LOST,
        CANNOT_CONNECT,
        OTHER,
    }

    fun userMessage(context: Context): String {
        if (this is Classified) return error.message
        val error = coreError(null)
        val args = error.messageArgs.orEmpty()
        val address = args["address"].orEmpty()
        return when (error.messageKey) {
            ErrorReason.INVALID_BASE_URL -> context.getString(R.string.error_invalid_base_url)
            ErrorReason.API_KEY_REJECTED -> context.getString(R.string.error_http_auth)
            ErrorReason.NO_CHAT_ENDPOINT -> context.getString(R.string.error_http_not_found)
            ErrorReason.SERVER_SAID -> args["said"] ?: error.message
            ErrorReason.SERVER_ERROR_STATUS ->
                context.getString(R.string.error_http_other, args["status"]?.toIntOrNull() ?: 0)
            ErrorReason.SEAT_REQUIRED -> context.getString(R.string.error_seat_required)
            ErrorReason.MODEL_SLOW_TO_RESPOND -> context.getString(R.string.error_network_timeout)
            ErrorReason.CONNECTION_DROPPED -> context.getString(R.string.error_network_lost)
            ErrorReason.SERVER_UNREACHABLE, ErrorReason.TRANSPORT_SECURITY_BLOCKED ->
                context.getString(R.string.error_network_other)
            ErrorReason.AGENT_REFUSED -> context.getString(R.string.agent_refused, address)
            ErrorReason.AGENT_UNKNOWN_HOST -> context.getString(R.string.agent_unknown_host, address)
            ErrorReason.AGENT_TIMED_OUT ->
                context.getString(R.string.agent_timed_out, address, args["seconds"]?.toIntOrNull() ?: 0)
            ErrorReason.AGENT_NO_NETWORK -> context.getString(R.string.agent_no_network, address)
            ErrorReason.NOT_A_CHAT_STREAM -> context.getString(R.string.error_not_speaking_sse)
            ErrorReason.SERVER_ANSWER_UNREADABLE -> context.getString(R.string.error_server_answer_unreadable)
            ErrorReason.CLEARTEXT_TO_PUBLIC_HOST -> context.getString(R.string.error_cleartext_public)
            ErrorReason.AMBIGUOUS_HOST_LITERAL -> context.getString(R.string.error_ambiguous_host)
            ErrorReason.NO_NETWORK_PATH -> context.getString(R.string.error_connectivity_timeout)
            ErrorReason.PROTOCOL_HUB_UNKNOWN_VERSION ->
                context.getString(R.string.error_protocol_hub_unknown, address)
            ErrorReason.PROTOCOL_HUB_BEHIND ->
                context.getString(R.string.error_protocol_hub_behind, address, args.int("hub"), args.int("client"))
            ErrorReason.PROTOCOL_CLIENT_BEHIND ->
                context.getString(R.string.error_protocol_app_behind, address, args.int("hub"), args.int("client"))
            ErrorReason.RATE_LIMITED -> context.getString(R.string.error_rate_limited_unstated)
            ErrorReason.RATE_LIMITED_UNTIL ->
                context.getString(
                    R.string.error_rate_limited_until,
                    DateFormat
                        .getTimeInstance(DateFormat.SHORT)
                        .format(Date((error.retryAfter ?: 0L) * 1000)),
                )
            else -> error.message
        }
    }

    val errorCode: ErrorCode
        get() = coreError(null).code

    val underlyingDescription: String
        get() = coreError(null).underlying.orEmpty()

    val reason: ErrorReason?
        get() = coreError(null).messageKey

    val messageArguments: Map<String, String>
        get() = coreError(null).messageArgs.orEmpty()

    fun sessionError(
        context: Context,
        messageId: String?,
    ): SessionError =
        (this as? Classified)?.error?.copy(messageId = messageId)
            ?: coreError(messageId).copy(message = userMessage(context))

    fun coreError(messageId: String?): SessionError =
        (this as? Classified)?.error?.copy(messageId = messageId)
            ?: WhelkJson.decodeFromString(
                SessionError.serializer(),
                clientFailureErrorJson(clientFailure(), messageId),
            )

    companion object {
        fun from(failure: ClientFailure): AdapterError =
            when (failure) {
                is ClientFailure.ServerRefused -> ServerRefused(failure.said)
                is ClientFailure.ProtocolMismatch ->
                    ProtocolMismatch(failure.address, failure.hub?.toInt(), failure.client.toInt())
                is ClientFailure.NotSpeakingSse -> NotSpeakingSse
                is ClientFailure.ServerAnswerUnreadable -> ServerAnswerUnreadable
                is ClientFailure.CleartextToPublicHost -> CleartextToPublicHost
                is ClientFailure.AmbiguousHostLiteral -> AmbiguousHostLiteral
                is ClientFailure.Chat ->
                    when (val chat = failure.failure) {
                        is ChatFailure.Http ->
                            Http(chat.status.toInt(), chat.body.decodeToString().takeIf { it.isNotEmpty() })
                        is ChatFailure.InvalidBaseUrl -> InvalidBaseUrl(chat.raw)
                        else -> classified(failure)
                    }
                else -> classified(failure)
            }

        private fun classified(failure: ClientFailure): AdapterError =
            Classified(WhelkJson.decodeFromString(SessionError.serializer(), clientFailureErrorJson(failure, null)))
    }

    private fun clientFailure(): ClientFailure =
        when (this) {
            is InvalidBaseUrl -> ClientFailure.Chat(ChatFailure.InvalidBaseUrl(raw))
            is Http ->
                ClientFailure.Chat(
                    ChatFailure.Http(status.toUShort(), serverMessage.orEmpty().toByteArray(), null, 0L),
                )
            is Network -> ClientFailure.Chat(ChatFailure.Transport(kind.core, detail))
            is ConnectivityTimeout -> ClientFailure.Chat(ChatFailure.ConnectivityTimeout(seconds.toUInt()))
            is NotSpeakingSse -> ClientFailure.NotSpeakingSse
            is ServerAnswerUnreadable -> ClientFailure.ServerAnswerUnreadable
            is CleartextToPublicHost -> ClientFailure.CleartextToPublicHost
            is AmbiguousHostLiteral -> ClientFailure.AmbiguousHostLiteral
            is AgentUnreachable -> ClientFailure.AgentUnreachable(address, seconds.toUInt(), cause.core)
            is ProtocolMismatch -> ClientFailure.ProtocolMismatch(address, hub?.toUInt(), client.toUInt())
            is ServerRefused -> ClientFailure.ServerRefused(said)
            is RateLimited -> ClientFailure.RateLimited(resetsAtEpochSeconds)
            is Classified -> throw IllegalStateException("a classified failure carries its own error")
        }
}

private val AdapterError.Kind.core: TransportFailure
    get() =
        when (this) {
            AdapterError.Kind.TIMED_OUT -> TransportFailure.TIMED_OUT
            AdapterError.Kind.CONNECTION_LOST -> TransportFailure.CONNECTION_LOST
            AdapterError.Kind.CANNOT_CONNECT -> TransportFailure.CANNOT_CONNECT
            AdapterError.Kind.OTHER -> TransportFailure.OTHER
        }

private val AdapterError.AgentUnreachable.Cause.core: UnreachableCause
    get() =
        when (this) {
            AdapterError.AgentUnreachable.Cause.REFUSED -> UnreachableCause.REFUSED
            AdapterError.AgentUnreachable.Cause.UNKNOWN_HOST -> UnreachableCause.UNKNOWN_HOST
            AdapterError.AgentUnreachable.Cause.TIMED_OUT -> UnreachableCause.TIMED_OUT
            AdapterError.AgentUnreachable.Cause.NO_NETWORK -> UnreachableCause.NO_NETWORK
        }

private fun Map<String, String>.int(key: String): Int = get(key)?.toIntOrNull() ?: 0

internal fun serverSentence(body: String?): String? = serverSentenceIn(body)

class AdapterException(
    val error: AdapterError,
) : Exception(error.underlyingDescription)
