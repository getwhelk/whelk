package app.whelk.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.PasswordVisualTransformation
import app.whelk.R
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import app.whelk.whelk
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.whelk_record.ArchiveImportSummary
import uniffi.whelk_record.RecordArchiveException

@Composable
fun RecordArchiveSection(modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val container = remember { context.whelk }

    val exportLost = stringResource(R.string.archive_export_lost)
    val exportDone = stringResource(R.string.archive_export_done)
    val exportFailed = stringResource(R.string.archive_export_failed)
    val passphraseRequired = stringResource(R.string.archive_passphrase_required)
    val passphraseMismatch = stringResource(R.string.archive_passphrase_mismatch)

    var passphrase by remember { mutableStateOf("") }
    var confirmation by remember { mutableStateOf("") }
    var asking by remember { mutableStateOf<Ask?>(null) }
    var pendingImport by remember { mutableStateOf<android.net.Uri?>(null) }
    var notice by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    var sealed by remember { mutableStateOf<ByteArray?>(null) }

    val create =
        rememberLauncherForActivityResult(
            ActivityResultContracts.CreateDocument("application/octet-stream"),
        ) { uri ->
            val bytes = sealed
            sealed = null
            val target = uri ?: return@rememberLauncherForActivityResult
            if (bytes == null) {
                notice = exportLost
                return@rememberLauncherForActivityResult
            }
            scope.launch {
                busy = true
                notice =
                    runCatching {
                        withContext(Dispatchers.IO) {
                            val stream =
                                context.contentResolver.openOutputStream(target)
                                    ?: error("no output stream for $target")
                            stream.use { it.write(bytes) }
                        }
                        exportDone
                    }.getOrElse { exportFailed }
                busy = false
            }
        }

    val pick =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            passphrase = ""
            pendingImport = uri ?: return@rememberLauncherForActivityResult
            asking = Ask.IMPORT
        }

    Column(modifier) {
        LedgerLabel(stringResource(R.string.archive_section), Modifier.padding(WhelkSpacing.large))
        HairlineDivider()
        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
        ) {
            Text(
                text = stringResource(R.string.archive_footer),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )
            OutlineButton(
                label = stringResource(R.string.archive_export),
                enabled = !busy,
                onClick = {
                    passphrase = ""
                    confirmation = ""
                    asking = Ask.EXPORT
                },
            )
            OutlineButton(
                label = stringResource(R.string.archive_import),
                enabled = !busy,
                onClick = { pick.launch(arrayOf("*/*")) },
            )
        }
    }

    when (asking) {
        Ask.EXPORT ->
            PassphraseDialog(
                title = stringResource(R.string.archive_export_title),
                message = stringResource(R.string.archive_export_warning),
                passphrase = passphrase,
                onPassphrase = { passphrase = it },
                confirmation = confirmation,
                onConfirmation = { confirmation = it },
                confirmLabel = stringResource(R.string.archive_export_confirm),
                onDismiss = { asking = null },
                onConfirm = {
                    asking = null
                    when {
                        passphrase.isEmpty() ->
                            notice = passphraseRequired
                        passphrase != confirmation ->
                            notice = passphraseMismatch
                        else -> {
                            val words = passphrase
                            passphrase = ""
                            confirmation = ""
                            scope.launch {
                                busy = true
                                val result = runCatching { container.conversations.exportArchive(words) }
                                busy = false
                                result
                                    .onSuccess {
                                        sealed = it
                                        create.launch("whelk-record")
                                    }.onFailure { notice = exportFailed }
                            }
                        }
                    }
                },
            )

        Ask.IMPORT ->
            PassphraseDialog(
                title = stringResource(R.string.archive_import_title),
                message = stringResource(R.string.archive_import_message),
                passphrase = passphrase,
                onPassphrase = { passphrase = it },
                confirmation = null,
                onConfirmation = {},
                confirmLabel = stringResource(R.string.archive_import_confirm),
                onDismiss = {
                    asking = null
                    pendingImport = null
                },
                onConfirm = {
                    asking = null
                    val source = pendingImport
                    pendingImport = null
                    val words = passphrase
                    passphrase = ""
                    if (source != null) {
                        scope.launch {
                            busy = true
                            notice = restore(context, container, source, words)
                            busy = false
                        }
                    }
                },
            )

        null -> Unit
    }

    notice?.let { text ->
        AlertDialog(
            onDismissRequest = { notice = null },
            confirmButton = {
                TextButton(onClick = { notice = null }) { Text(stringResource(R.string.ok)) }
            },
            title = { Text(stringResource(R.string.archive_section)) },
            text = { Text(text) },
        )
    }
}

private enum class Ask { EXPORT, IMPORT }

private suspend fun restore(
    context: android.content.Context,
    container: app.whelk.AppContainer,
    source: android.net.Uri,
    passphrase: String,
): String =
    try {
        val bytes =
            withContext(Dispatchers.IO) {
                context.contentResolver.openInputStream(source)?.use { it.readBytes() }
            } ?: return context.getString(R.string.archive_import_unreadable)

        val summary =
            container.conversations.importArchive(
                sealed = bytes,
                passphrase = passphrase,
                cutOffMessage = context.getString(app.whelk.core.R.string.repair_cut_off),
                noReplyMessage = context.getString(app.whelk.core.R.string.repair_no_reply),
            )

        sentence(context, summary)
    } catch (_: RecordArchiveException.NotAnArchive) {
        context.getString(R.string.archive_import_not_an_archive)
    } catch (_: RecordArchiveException.WrongPassphraseOrDamaged) {
        context.getString(R.string.archive_import_wrong_passphrase)
    } catch (_: RecordArchiveException.UnsupportedVersion) {
        context.getString(R.string.archive_import_newer_build)
    } catch (_: Exception) {
        context.getString(R.string.archive_import_failed)
    }

internal fun sentence(
    context: android.content.Context,
    summary: ArchiveImportSummary,
): String {
    if (summary.conversations == 0u && summary.projects == 0u && summary.servers == 0u) {
        return context.getString(R.string.archive_import_empty)
    }

    fun plural(
        id: Int,
        count: UInt,
    ) = context.resources.getQuantityString(id, count.toInt(), count.toInt())

    val counts =
        context.getString(
            R.string.archive_import_counts,
            plural(R.plurals.archive_import_conversations, summary.conversations),
            plural(R.plurals.archive_import_projects, summary.projects),
            plural(R.plurals.archive_import_servers, summary.servers),
        )
    val withKeys =
        if (summary.serversNeedingKeys > 0u) {
            plural(R.plurals.archive_import_keys_needed, summary.serversNeedingKeys)
        } else {
            null
        }
    val dropped =
        if (summary.eventsDropped > 0u) {
            plural(R.plurals.archive_import_events_dropped, summary.eventsDropped)
        } else {
            null
        }
    return listOfNotNull(counts, withKeys, dropped).joinToString(" ")
}

@Composable
private fun PassphraseDialog(
    title: String,
    message: String,
    passphrase: String,
    onPassphrase: (String) -> Unit,
    confirmation: String?,
    onConfirmation: (String) -> Unit,
    confirmLabel: String,
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton(onClick = onConfirm) { Text(confirmLabel) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                Text(
                    text = message,
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                )
                LedgerTextField(
                    value = passphrase,
                    onValueChange = onPassphrase,
                    placeholder = stringResource(R.string.archive_passphrase),
                    visualTransformation = PasswordVisualTransformation(),
                )
                confirmation?.let {
                    LedgerTextField(
                        value = it,
                        onValueChange = onConfirmation,
                        placeholder = stringResource(R.string.archive_passphrase_again),
                        visualTransformation = PasswordVisualTransformation(),
                    )
                }
            }
        },
    )
}
