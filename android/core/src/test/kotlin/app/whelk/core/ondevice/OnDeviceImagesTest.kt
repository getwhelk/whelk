package app.whelk.core.ondevice

import app.whelk.core.adapter.ChatMessage
import app.whelk.core.adapter.ChatRequest
import app.whelk.core.adapter.MessageAttachment
import app.whelk.core.event.Role
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Base64

class OnDeviceImagesTest {
    private fun image(body: String) =
        MessageAttachment(
            kind = MessageAttachment.Kind.IMAGE,
            mimeType = "image/png",
            base64 = Base64.getEncoder().encodeToString(body.encodeToByteArray()),
        )

    private fun text(body: String) =
        MessageAttachment(
            kind = MessageAttachment.Kind.TEXT,
            mimeType = "text/plain",
            base64 = Base64.getEncoder().encodeToString(body.encodeToByteArray()),
        )

    private fun request(vararg attachments: MessageAttachment) =
        ChatRequest(
            model = "gemini-nano",
            messages = listOf(ChatMessage(Role.USER, "look", attachments.toList())),
        )

    @Test
    fun `it decodes image attachments to their bytes`() {
        val bytes = OnDeviceImages.bytes(request(image("one"), image("two")))
        assertEquals(2, bytes.size)
        assertEquals("one", bytes[0].decodeToString())
        assertEquals("two", bytes[1].decodeToString())
    }

    @Test
    fun `it keeps only image parts`() {
        val bytes = OnDeviceImages.bytes(request(text("notes"), image("shot")))
        assertEquals(1, bytes.size)
        assertEquals("shot", bytes[0].decodeToString())
    }

    @Test
    fun `a turn with no image yields no bytes`() {
        assertTrue(OnDeviceImages.bytes(request(text("notes"))).isEmpty())
    }

    @Test
    fun `it caps the count at the model limit and keeps the most recent`() {
        val many = (1..12).map { image("img$it") }.toTypedArray()
        val bytes = OnDeviceImages.bytes(request(*many))
        assertEquals(OnDeviceImages.MAX_IMAGES_PER_TURN, bytes.size)
        assertEquals("img3", bytes.first().decodeToString())
        assertEquals("img12", bytes.last().decodeToString())
    }
}
