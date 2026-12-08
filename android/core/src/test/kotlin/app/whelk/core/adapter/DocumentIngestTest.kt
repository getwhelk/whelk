package app.whelk.core.adapter

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DocumentIngestTest {
    private fun text(
        body: String,
        name: String? = "notes.txt",
    ) = MessageAttachment(
        kind = MessageAttachment.Kind.TEXT,
        mimeType = "text/plain",
        filename = name,
        base64 =
            java.util.Base64
                .getEncoder()
                .encodeToString(body.encodeToByteArray()),
    )

    @Test
    fun `an image is classified as an image part`() {
        val attachment =
            DocumentIngest.attachmentForImport("bytes".encodeToByteArray(), "image/png", "shot.png")
        assertEquals(MessageAttachment.Kind.IMAGE, attachment?.kind)
        assertTrue(attachment!!.kind.isImagePart)
    }

    @Test
    fun `source and config files are text-shaped`() {
        listOf(
            "text/plain",
            "text/x-kotlin",
            "application/json",
            "application/xml",
            "application/x-yaml",
            "application/vnd.api+json",
        ).forEach { mime ->
            assertEquals(
                "$mime should be treated as text",
                MessageAttachment.Kind.TEXT,
                DocumentIngest.attachmentForImport("{}".encodeToByteArray(), mime, "f")?.kind,
            )
        }
    }

    @Test
    fun `a pdf is its own kind, not an image part`() {
        val attachment =
            DocumentIngest.attachmentForImport("%PDF".encodeToByteArray(), "application/pdf", "a.pdf")
        assertEquals(MessageAttachment.Kind.PDF, attachment?.kind)
        assertTrue("a pdf is inlined as text, never sent as an image part", !attachment!!.kind.isImagePart)
    }

    @Test
    fun `untyped bytes are text only when they decode as UTF-8`() {
        assertEquals(
            MessageAttachment.Kind.TEXT,
            DocumentIngest.attachmentForImport("hello".encodeToByteArray(), null, null)?.kind,
        )
        val binary = byteArrayOf(0xC3.toByte(), 0x28, 0x00, 0xFF.toByte())
        assertNull(
            "undecodable bytes with no declared type must be refused",
            DocumentIngest.attachmentForImport(binary, null, null),
        )
    }

    @Test
    fun `an unknown binary type is refused`() {
        assertNull(
            DocumentIngest.attachmentForImport(
                byteArrayOf(1, 2, 3),
                "application/octet-stream",
                "blob.bin",
            ),
        )
    }

    @Test
    fun `a mime type with parameters is still recognized`() {
        assertEquals(
            MessageAttachment.Kind.TEXT,
            DocumentIngest.attachmentForImport("x".encodeToByteArray(), "text/plain; charset=utf-8", "f")?.kind,
        )
    }

    @Test
    fun `text is extracted verbatim`() {
        assertEquals("fn main() {}", DocumentIngest.documentText(text("fn main() {}")))
    }

    @Test
    fun `an image yields no text`() {
        val image =
            MessageAttachment(
                kind = MessageAttachment.Kind.IMAGE,
                mimeType = "image/png",
                base64 = "AAAA",
            )
        assertNull(DocumentIngest.documentText(image))
    }

    @Test
    fun `a document's text is folded into the prompt, labeled by filename`() {
        val prompt = DocumentIngest.promptText("explain this", listOf(text("fn main() {}", "main.rs")))
        assertTrue(prompt.startsWith("explain this"))
        assertTrue("the filename labels the block", prompt.contains("\"main.rs\""))
        assertTrue(prompt.contains("fn main() {}"))
    }

    @Test
    fun `a document with no extractable text still reaches the model as a labeled block`() {
        val pdf =
            MessageAttachment(
                kind = MessageAttachment.Kind.PDF,
                mimeType = "application/pdf",
                filename = "report.pdf",
                base64 = "JVBERi0=",
            )
        val prompt = DocumentIngest.promptText("summarize", listOf(pdf))
        assertTrue(prompt.contains("\"report.pdf\""))
        assertTrue("it must say it could not be read", prompt.contains("no extractable text"))
    }

    @Test
    fun `images are not folded into the prompt, because they ride as parts`() {
        val image =
            MessageAttachment(
                kind = MessageAttachment.Kind.IMAGE,
                mimeType = "image/png",
                filename = "shot.png",
                base64 = "AAAA",
            )
        assertEquals("look", DocumentIngest.promptText("look", listOf(image)))
    }

    @Test
    fun `no attachments leaves the prompt untouched`() {
        assertEquals("hello", DocumentIngest.promptText("hello", emptyList()))
    }

    @Test
    fun `an empty prompt with a document becomes the document`() {
        val prompt = DocumentIngest.promptText("", listOf(text("body", "a.txt")))
        assertTrue(prompt.startsWith("Attached file"))
    }
}
