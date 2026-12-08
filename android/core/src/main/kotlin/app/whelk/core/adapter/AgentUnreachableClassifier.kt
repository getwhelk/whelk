package app.whelk.core.adapter

import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.UnknownHostException

object AgentUnreachableClassifier {
    fun classify(
        failure: Throwable,
        address: String,
        seconds: Int,
    ): AdapterError.AgentUnreachable? {
        val cause =
            when (failure) {
                is ConnectException -> AdapterError.AgentUnreachable.Cause.REFUSED

                is NoRouteToHostException -> AdapterError.AgentUnreachable.Cause.NO_NETWORK

                is UnknownHostException -> AdapterError.AgentUnreachable.Cause.UNKNOWN_HOST

                is SocketTimeoutException -> AdapterError.AgentUnreachable.Cause.TIMED_OUT

                else -> return null
            }
        return AdapterError.AgentUnreachable(address = address, seconds = seconds, cause = cause)
    }
}
