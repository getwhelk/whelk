package app.whelk.core.ondevice

import app.whelk.core.adapter.ChatRequest
import app.whelk.core.event.SessionEvent
import kotlinx.coroutines.flow.Flow

interface OnDeviceEngine {
    val displayName: String

    val modelId: String

    val inputTokenLimit: Int?

    val acceptsImages: Boolean

    suspend fun availability(): Availability

    fun stream(request: ChatRequest): Flow<SessionEvent>

    sealed interface Availability {
        data object Available : Availability

        data object Downloadable : Availability

        data class Unsupported(
            val reason: Reason,
        ) : Availability

        enum class Reason {
            NOT_IN_THIS_BUILD,

            DEVICE_TOO_OLD,

            BOOTLOADER_UNLOCKED,

            AICORE_UNAVAILABLE,

            UNKNOWN,
        }
    }
}

object NoOnDeviceEngine : OnDeviceEngine {
    override val displayName: String = "On device"

    override val modelId: String = "none"
    override val inputTokenLimit: Int? = null
    override val acceptsImages: Boolean = false

    override suspend fun availability(): OnDeviceEngine.Availability =
        OnDeviceEngine.Availability.Unsupported(
            OnDeviceEngine.Availability.Reason.NOT_IN_THIS_BUILD,
        )

    override fun stream(request: ChatRequest): Flow<SessionEvent> =
        throw UnsupportedOperationException(
            "this build has no on-device tier; the router must not route here",
        )
}
