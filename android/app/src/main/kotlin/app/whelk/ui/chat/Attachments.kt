package app.whelk.ui.chat

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.core.content.FileProvider
import app.whelk.R
import app.whelk.core.adapter.DocumentIngest
import app.whelk.core.adapter.MessageAttachment
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.whelk_core.attachmentLimitBytes
import java.io.File

internal suspend fun readAttachment(
    context: Context,
    uri: Uri,
): MessageAttachment? =
    withContext(Dispatchers.IO) {
        val resolver = context.contentResolver
        val mime = resolver.getType(uri)
        val name =
            runCatching {
                resolver.query(uri, null, null, null, null)?.use { cursor ->
                    val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (index >= 0 && cursor.moveToFirst()) cursor.getString(index) else null
                }
            }.getOrNull()

        val bytes =
            runCatching {
                resolver.openInputStream(uri)?.use { stream ->
                    stream.readAtMost(attachmentLimitBytes().toInt())
                }
            }.getOrNull() ?: return@withContext null

        DocumentIngest.attachmentForImport(bytes, mime, name)
    }

internal fun newCameraCaptureUri(context: Context): Uri {
    val dir = File(context.cacheDir, "camera").apply { mkdirs() }
    val file = File(dir, "photo-${System.currentTimeMillis()}.jpg")
    return FileProvider.getUriForFile(context, "${context.packageName}.exports", file)
}

private fun java.io.InputStream.readAtMost(limit: Int): ByteArray? {
    val buffer = ByteArray(limit + 1)
    var filled = 0
    while (filled < buffer.size) {
        val read = read(buffer, filled, buffer.size - filled)
        if (read < 0) break
        filled += read
    }
    return if (filled > limit) null else buffer.copyOf(filled)
}

internal const val MAX_ATTACHMENTS_PER_TURN = 8

@Composable
internal fun AttachmentStrip(
    attachments: List<MessageAttachment>,
    onRemove: (MessageAttachment) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier
            .fillMaxWidth()
            .background(WhelkTheme.colors.surface)
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = WhelkSpacing.medium, vertical = WhelkSpacing.small),
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        attachments.forEach { attachment ->
            val removeLabel =
                stringResource(
                    R.string.a11y_remove_attachment,
                    attachment.filename ?: stringResource(R.string.attachment_unnamed),
                )
            Row(
                Modifier
                    .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
                    .padding(horizontal = WhelkSpacing.small, vertical = WhelkSpacing.tight),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                Text(
                    text = attachment.filename ?: attachment.kind.wire,
                    style = WhelkTheme.type.data(12),
                    color = WhelkTheme.colors.foreground,
                )
                if (attachment.kind == MessageAttachment.Kind.PDF) {
                    Text(
                        text = stringResource(R.string.attachment_text_not_read),
                        style = WhelkTheme.type.label(10),
                        color = WhelkTheme.colors.secondary,
                    )
                }
                Text(
                    text = "×",
                    style = WhelkTheme.type.ui(16),
                    color = WhelkTheme.colors.accent,
                    modifier =
                        Modifier
                            .minimumInteractiveComponentSize()
                            .clickable(role = Role.Button) { onRemove(attachment) }
                            .semantics { contentDescription = removeLabel },
                )
            }
        }
    }
}
