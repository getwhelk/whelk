package app.whelk.core.storage

import app.whelk.core.adapter.MessageAttachment
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.whelk_record.AttachmentRow
import java.util.Base64
import java.util.UUID

class AttachmentStore(
    private val record: WhelkRecord,
) {
    private val store get() = record.store

    suspend fun save(
        conversationId: String,
        messageId: String,
        attachments: List<MessageAttachment>,
    ) = withContext(Dispatchers.IO) {
        if (attachments.isEmpty()) return@withContext
        store.addAttachments(rows(conversationId, messageId, attachments))
    }

    suspend fun replaceForMessage(
        conversationId: String,
        messageId: String,
        attachments: List<MessageAttachment>,
    ) = withContext(Dispatchers.IO) {
        store.replaceAttachments(conversationId, messageId, rows(conversationId, messageId, attachments))
    }

    suspend fun deleteForMessage(
        conversationId: String,
        messageId: String,
    ) = withContext(Dispatchers.IO) { store.deleteAttachments(conversationId, messageId) }

    suspend fun forConversation(conversationId: String): Map<String, List<MessageAttachment>> =
        withContext(Dispatchers.IO) { grouped(conversationId, withBytes = false) }

    suspend fun bytes(attachmentId: String): ByteArray? =
        withContext(Dispatchers.IO) {
            store.attachmentBytes(attachmentId)
        }

    suspend fun forHistory(conversationId: String): Map<String, List<MessageAttachment>> =
        withContext(Dispatchers.IO) { grouped(conversationId, withBytes = true) }

    suspend fun forMessage(
        conversationId: String,
        messageId: String,
    ): List<MessageAttachment> =
        withContext(Dispatchers.IO) {
            store.attachmentsForMessage(conversationId, messageId).map { it.attachment(withBytes = true) }
        }

    private fun grouped(
        conversationId: String,
        withBytes: Boolean,
    ): Map<String, List<MessageAttachment>> =
        store
            .attachmentsIn(conversationId, withBytes)
            .filter { it.messageId != DRAFT_MESSAGE_ID }
            .groupBy({ it.messageId }) { it.attachment(withBytes) }

    private fun rows(
        conversationId: String,
        messageId: String,
        attachments: List<MessageAttachment>,
    ): List<AttachmentRow> {
        val now = System.currentTimeMillis()
        return attachments.map {
            AttachmentRow(
                id = UUID.randomUUID().toString(),
                conversationId = conversationId,
                messageId = messageId,
                kind = it.kind.wire,
                mimeType = it.mimeType,
                filename = it.filename,
                data = Base64.getDecoder().decode(it.base64),
                createdAt = now,
            )
        }
    }
}

const val DRAFT_MESSAGE_ID = "draft"

internal fun kindOf(spelling: String): MessageAttachment.Kind =
    MessageAttachment.Kind.entries.firstOrNull { it.wire == spelling } ?: MessageAttachment.Kind.PDF

private fun AttachmentRow.attachment(withBytes: Boolean): MessageAttachment =
    MessageAttachment(
        id = id,
        kind = kindOf(kind),
        mimeType = mimeType,
        filename = filename,
        base64 = if (withBytes) Base64.getEncoder().encodeToString(data) else "",
    )
