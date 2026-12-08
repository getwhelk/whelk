package app.whelk.core.adapter

import uniffi.whelk_core.IngestKind
import uniffi.whelk_core.PromptDocument
import uniffi.whelk_core.ingestRule
import uniffi.whelk_core.ingestText
import uniffi.whelk_core.promptWithDocuments
import java.util.Base64

object DocumentIngest {
    fun attachmentForImport(
        bytes: ByteArray,
        mimeType: String?,
        filename: String?,
    ): MessageAttachment? {
        val rule = ingestRule(mimeType, bytes) ?: return null
        val kind =
            when (rule.kind) {
                IngestKind.IMAGE -> MessageAttachment.Kind.IMAGE
                IngestKind.PDF -> MessageAttachment.Kind.PDF
                IngestKind.TEXT -> MessageAttachment.Kind.TEXT
            }
        return MessageAttachment(
            kind = kind,
            mimeType = rule.mimeType,
            filename = filename,
            base64 = Base64.getEncoder().encodeToString(bytes),
        )
    }

    fun documentText(attachment: MessageAttachment): String? =
        when (attachment.kind) {
            MessageAttachment.Kind.IMAGE -> null
            MessageAttachment.Kind.PDF -> null
            MessageAttachment.Kind.TEXT ->
                runCatching { Base64.getDecoder().decode(attachment.base64) }.getOrNull()?.let(::ingestText)
        }

    fun promptText(
        text: String,
        attachments: List<MessageAttachment>,
        extract: (MessageAttachment) -> String? = ::documentText,
    ): String =
        promptWithDocuments(
            text,
            attachments.filterNot { it.kind.isImagePart }.map { PromptDocument(it.filename, extract(it)) },
        )
}
