package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.whelk.R
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.ArtifactEntry
import uniffi.whelk_core.DocumentArtifact
import java.text.DateFormat
import java.util.Date

@Composable
fun ArtifactGalleryScreen(
    artifacts: List<ArtifactEntry>,
    documents: List<DocumentArtifact>,
    conversationTitles: Map<String, String>,
    onBack: () -> Unit,
    onOpenConversation: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    var previewing by remember { mutableStateOf<ArtifactEntry?>(null) }
    var reading by remember { mutableStateOf<DocumentArtifact?>(null) }
    reading?.let { DocumentReaderDialog(it) { reading = null } }
    previewing?.let { artifact ->
        ArtifactPreviewDialog(artifact = artifact, onClose = { previewing = null })
    }

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .statusBarsPadding(),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            TextLink(text = stringResource(R.string.back), onClick = onBack)
            Text(
                text = stringResource(R.string.artifact_gallery),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()

        if (artifacts.isEmpty() && documents.isEmpty()) {
            Column(
                Modifier.fillMaxWidth().padding(WhelkSpacing.large),
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
            ) {
                Text(
                    text = stringResource(R.string.artifact_gallery_empty_title),
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
                Text(
                    text = stringResource(R.string.artifact_gallery_empty),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.foreground,
                )
            }
            return@Column
        }

        LazyColumn(Modifier.fillMaxSize()) {
            if (documents.isNotEmpty()) {
                item { LedgerLabel(stringResource(R.string.documents), Modifier.padding(WhelkSpacing.large)) }
            }
            items(documents, key = { "doc-${it.conversationId}-${it.documentId}" }) { document ->
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clickable(onClick = { reading = document }, role = Role.Button)
                        .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
                ) {
                    Text(document.title, style = WhelkTheme.type.ui(17), color = WhelkTheme.colors.foreground)
                    Text(
                        stringResource(R.string.document_revisions, document.revisions.size),
                        style = WhelkTheme.type.ui(12),
                        color = WhelkTheme.colors.secondary,
                    )
                }
                HairlineDivider()
            }
            items(artifacts, key = { "${it.conversationId}${it.messageId}${it.index}" }) { artifact ->
                ArtifactRow(
                    artifact = artifact,
                    conversationTitle = conversationTitles[artifact.conversationId],
                    onPreview = { previewing = artifact },
                    onOpenConversation = { onOpenConversation(artifact.conversationId) },
                )
                HairlineDivider()
            }
        }
    }
}

@Composable
private fun ArtifactRow(
    artifact: ArtifactEntry,
    conversationTitle: String?,
    onPreview: () -> Unit,
    onOpenConversation: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(onClick = onPreview, role = Role.Button)
            .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                text = artifact.title,
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
            Row(
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.padding(top = 2.dp),
            ) {
                conversationTitle?.takeIf { it.isNotEmpty() }?.let {
                    Text(
                        text = it,
                        style = WhelkTheme.type.ui(12),
                        color = WhelkTheme.colors.secondary,
                    )
                }
                Text(
                    text =
                        DateFormat
                            .getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT)
                            .format(Date(artifact.createdAtMs)),
                    style = WhelkTheme.type.data(11),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }
        Text(
            text = stringResource(R.string.artifact_open_conversation),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.accent,
            modifier = Modifier.clickable(onClick = onOpenConversation, role = Role.Button),
        )
    }
}
