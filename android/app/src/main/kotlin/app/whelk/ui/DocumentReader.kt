package app.whelk.ui

import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.whelk.R
import app.whelk.core.event.Segment
import app.whelk.core.event.ToolCallStatus
import app.whelk.core.event.TranscriptMessage
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.MarkdownText
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.DocumentArtifact
import uniffi.whelk_core.DocumentCall
import uniffi.whelk_core.PatchLine
import uniffi.whelk_core.PatchLineKind
import uniffi.whelk_core.documentCall
import uniffi.whelk_core.documentDiff

fun documentCards(message: TranscriptMessage): List<DocumentCall> =
    message.segments
        .filterIsInstance<Segment.Tool>()
        .filter { it.view.status == ToolCallStatus.COMPLETED }
        .mapNotNull { documentCall(it.view.name, it.view.arguments) }
        .associateBy { it.documentId }
        .values
        .toList()

@Composable
fun DocumentCard(
    call: DocumentCall,
    onOpen: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(vertical = WhelkSpacing.small)
            .background(WhelkTheme.colors.surface)
            .border(WhelkSpacing.hairline, WhelkTheme.colors.hairlineEmphasis, RectangleShape)
            .clickable(onClick = onOpen, role = Role.Button)
            .padding(WhelkSpacing.medium),
        horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Text(
            call.title,
            style = WhelkTheme.type.ui(15),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.weight(1f),
        )
        Text("›", style = WhelkTheme.type.ui(15), color = WhelkTheme.colors.secondary)
    }
}

private enum class Pane { PREVIEW, MARKDOWN, CHANGES }

internal fun previousRevision(
    index: Int,
    last: Int,
): Int = if (index == 0) last else index - 1

internal fun revisionChanges(
    document: DocumentArtifact,
    index: Int,
): List<PatchLine> {
    val earlier =
        document.revisions
            .getOrNull(index - 1)
            ?.markdown
            .orEmpty()
    return documentDiff(earlier, document.revisions[index].markdown)
}

@Composable
fun DocumentReaderDialog(
    document: DocumentArtifact,
    onClose: () -> Unit,
) {
    var selected by remember(document.documentId) { mutableStateOf<Int?>(null) }
    var pane by remember { mutableStateOf(Pane.PREVIEW) }
    val last = document.revisions.size - 1
    val index = (selected ?: last).coerceAtMost(last)
    val revision = document.revisions.getOrNull(index) ?: return
    val clipboard = LocalClipboardManager.current
    val context = LocalContext.current
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(Modifier.fillMaxSize().background(WhelkTheme.colors.background).statusBarsPadding()) {
            FlowRow(
                Modifier.fillMaxWidth().padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
            ) {
                TextLink(text = stringResource(R.string.back), onClick = onClose)
                Text(revision.title, style = WhelkTheme.type.ui(17), color = WhelkTheme.colors.foreground)
            }
            FlowRow(
                Modifier.fillMaxWidth().padding(horizontal = WhelkSpacing.large),
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
            ) {
                PaneLink(stringResource(R.string.document_preview), pane == Pane.PREVIEW) { pane = Pane.PREVIEW }
                PaneLink(stringResource(R.string.document_markdown), pane == Pane.MARKDOWN) { pane = Pane.MARKDOWN }
                PaneLink(stringResource(R.string.changes), pane == Pane.CHANGES) { pane = Pane.CHANGES }
                TextLink(stringResource(R.string.document_revision, index + 1, last + 1), {
                    selected = previousRevision(index, last)
                })
                TextLink(
                    stringResource(R.string.answer_copy),
                    { clipboard.setText(AnnotatedString(revision.markdown)) },
                )
                TextLink(stringResource(R.string.answer_share), {
                    val send =
                        Intent(
                            Intent.ACTION_SEND,
                        ).setType("text/plain").putExtra(Intent.EXTRA_TEXT, revision.markdown)
                    context.startActivity(Intent.createChooser(send, null))
                })
            }
            HairlineDivider()
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(WhelkSpacing.large)) {
                when (pane) {
                    Pane.PREVIEW -> MarkdownText(revision.markdown)
                    Pane.MARKDOWN ->
                        Text(
                            revision.markdown,
                            style = WhelkTheme.type.data(12),
                            color = WhelkTheme.colors.foreground,
                        )
                    Pane.CHANGES -> {
                        revisionChanges(document, index).forEach { line ->
                            val color =
                                when (line.kind) {
                                    PatchLineKind.ADDITION -> WhelkTheme.colors.success
                                    PatchLineKind.DELETION -> WhelkTheme.colors.failure
                                    else -> WhelkTheme.colors.foreground
                                }
                            Text(line.text.ifEmpty { " " }, style = WhelkTheme.type.data(12), color = color)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PaneLink(
    label: String,
    chosen: Boolean,
    onClick: () -> Unit,
) {
    TextLink(
        text = label,
        onClick = onClick,
        color = if (chosen) WhelkTheme.colors.foreground else WhelkTheme.colors.accent,
    )
}
