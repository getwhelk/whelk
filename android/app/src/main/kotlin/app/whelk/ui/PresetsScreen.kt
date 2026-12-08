package app.whelk.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import app.whelk.R
import app.whelk.core.preset.PresetSignatureVerifier
import app.whelk.core.storage.Preset
import app.whelk.core.storage.PresetProvenanceNote
import app.whelk.core.storage.presetProvenanceNote
import app.whelk.core.storage.shared
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.ModelSelector
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.checkPresetProvenance

@Composable
fun PresetsDetail(
    presets: List<Preset>,
    knownModels: List<String>,
    onStart: (Preset) -> Unit,
    onSave: (Preset) -> Unit,
    onDelete: (Preset) -> Unit,
    onShare: (Preset) -> Unit,
    onImport: () -> Unit,
) {
    var editing by remember { mutableStateOf<Preset?>(null) }

    editing?.let { draft ->
        PresetEditor(
            preset = draft,
            knownModels = knownModels,
            onSave = {
                onSave(it)
                editing = null
            },
            onCancel = { editing = null },
        )
        return
    }

    Column {
        if (presets.isEmpty()) {
            Text(
                text = stringResource(R.string.presets_empty),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
                modifier = Modifier.padding(WhelkSpacing.large),
            )
        } else {
            presets.forEach { preset ->
                PresetRow(
                    preset = preset,
                    onStart = { onStart(preset) },
                    onEdit = { editing = preset },
                    onShare = { onShare(preset) },
                    onDelete = { onDelete(preset) },
                )
                HairlineDivider()
            }
        }

        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            AccentButton(
                label = stringResource(R.string.presets_new),
                onClick = { editing = Preset(name = "") },
            )
            OutlineButton(label = stringResource(R.string.presets_import), onClick = onImport)
        }
    }
}

@Composable
private fun PresetRow(
    preset: Preset,
    onStart: () -> Unit,
    onEdit: () -> Unit,
    onShare: () -> Unit,
    onDelete: () -> Unit,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(onClick = onStart, role = Role.Button)
            .padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Text(
            text = preset.name.ifBlank { stringResource(R.string.presets_untitled) },
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
        )
        if (preset.systemPrompt.isNotBlank()) {
            Text(
                text = preset.systemPrompt,
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.secondary,
                maxLines = 2,
            )
        }
        preset.author?.takeIf { it.isNotBlank() }?.let {
            Text(
                text = stringResource(R.string.presets_author, it),
                style = WhelkTheme.type.data(11),
                color = WhelkTheme.colors.secondary,
            )
        }
        provenanceNote(preset)?.let { note ->
            Text(
                text = note.sentence(),
                style = WhelkTheme.type.ui(11),
                color =
                    if (note.isFailure) {
                        WhelkTheme.colors.failure
                    } else {
                        WhelkTheme.colors.foreground
                    },
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
            Text(
                text = stringResource(R.string.presets_edit),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.accent,
                modifier = Modifier.clickable(onClick = onEdit, role = Role.Button),
            )
            Text(
                text = stringResource(R.string.presets_share),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.accent,
                modifier = Modifier.clickable(onClick = onShare, role = Role.Button),
            )
            Text(
                text = stringResource(R.string.presets_delete),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.failure,
                modifier = Modifier.clickable(onClick = onDelete, role = Role.Button),
            )
        }
    }
}

@Composable
private fun provenanceNote(preset: Preset): PresetProvenanceNote? {
    val note =
        remember(preset) {
            if (preset.fingerprint == null && preset.origin == null) {
                PresetProvenanceNote.Silent
            } else {
                presetProvenanceNote(
                    checkPresetProvenance(
                        preset.shared(),
                        publicKey = ByteArray(0),
                        verifier = PresetSignatureVerifier,
                    ),
                    preset.origin,
                )
            }
        }
    return note.takeIf { it !is PresetProvenanceNote.Silent }
}

@Composable
private fun PresetProvenanceNote.sentence(): String =
    when (this) {
        is PresetProvenanceNote.Silent -> ""
        is PresetProvenanceNote.Unrecorded -> stringResource(R.string.preset_provenance_unrecorded)
        is PresetProvenanceNote.Altered -> stringResource(R.string.preset_provenance_altered)
        is PresetProvenanceNote.FromTeam -> stringResource(R.string.preset_provenance_team)
        is PresetProvenanceNote.FromFile -> stringResource(R.string.preset_provenance_file)
        is PresetProvenanceNote.Signed -> stringResource(R.string.preset_provenance_signed, by)
        is PresetProvenanceNote.SignatureRejected ->
            stringResource(R.string.preset_provenance_rejected)
    }

@Composable
private fun PresetEditor(
    preset: Preset,
    knownModels: List<String>,
    onSave: (Preset) -> Unit,
    onCancel: () -> Unit,
) {
    var name by remember { mutableStateOf(preset.name) }
    var prompt by remember { mutableStateOf(preset.systemPrompt) }
    var model by remember { mutableStateOf(preset.modelId ?: "") }
    var connectors by remember { mutableStateOf(preset.connectorIds.joinToString(", ")) }

    Column(
        Modifier
            .fillMaxWidth()
            .padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        LedgerLabel(stringResource(R.string.presets_name))
        LedgerTextField(
            value = name,
            onValueChange = { name = it },
            placeholder = stringResource(R.string.presets_name_hint),
            modifier = Modifier.fillMaxWidth(),
        )

        LedgerLabel(stringResource(R.string.presets_prompt))
        LedgerTextField(
            value = prompt,
            onValueChange = { prompt = it },
            placeholder = stringResource(R.string.presets_prompt_hint),
            singleLine = false,
            modifier = Modifier.fillMaxWidth(),
        )

        LedgerLabel(stringResource(R.string.presets_model))
        ModelSelector(
            models = knownModels,
            selected = model.ifBlank { null },
            onSelect = { model = it },
        )
        LedgerTextField(
            value = model,
            onValueChange = { model = it },
            placeholder = stringResource(R.string.presets_model_hint),
            mono = true,
            modifier = Modifier.fillMaxWidth(),
        )

        LedgerLabel(stringResource(R.string.presets_connectors))
        LedgerTextField(
            value = connectors,
            onValueChange = { connectors = it },
            // lint-copy: not-user-facing example connector ids
            placeholder = "github, notion",
            mono = true,
            modifier = Modifier.fillMaxWidth(),
        )

        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
            AccentButton(
                label = stringResource(R.string.presets_save),
                enabled = name.isNotBlank(),
                onClick = {
                    onSave(
                        preset.copy(
                            name = name.trim(),
                            systemPrompt = prompt,
                            modelId = model.trim().ifBlank { null },
                            connectorIds =
                                connectors
                                    .split(",")
                                    .map { it.trim() }
                                    .filter { it.isNotEmpty() },
                        ),
                    )
                },
            )
            OutlineButton(label = stringResource(R.string.presets_cancel), onClick = onCancel)
        }
    }
}
