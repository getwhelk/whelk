package app.whelk.core.ondevice

import app.whelk.core.adapter.ChatRequest
import java.util.Base64

object OnDeviceImages {
    const val MAX_IMAGES_PER_TURN: Int = 10

    fun bytes(
        request: ChatRequest,
        max: Int = MAX_IMAGES_PER_TURN,
    ): List<ByteArray> =
        request.messages
            .flatMap { it.attachments }
            .filter { it.kind.isImagePart }
            .mapNotNull { runCatching { Base64.getDecoder().decode(it.base64) }.getOrNull() }
            .filter { it.isNotEmpty() }
            .takeLast(max)
}
