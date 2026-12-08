package app.whelk.ui.setup

import app.whelk.core.ondevice.OnDeviceEngine

sealed interface OnDevicePresence {
    data object Ready : OnDevicePresence

    data class Recoverable(
        val reason: String,
    ) : OnDevicePresence

    data object Absent : OnDevicePresence

    val available: Boolean
        get() = this is Ready
}

fun OnDeviceEngine.Availability?.setupPresence(reason: () -> String): OnDevicePresence =
    when (this) {
        is OnDeviceEngine.Availability.Available -> OnDevicePresence.Ready
        is OnDeviceEngine.Availability.Downloadable -> OnDevicePresence.Recoverable(reason())
        is OnDeviceEngine.Availability.Unsupported, null -> OnDevicePresence.Absent
    }
