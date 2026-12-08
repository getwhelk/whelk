package app.whelk.ui.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

@Composable
internal fun AddToSessionSheet(
    hasAgentServer: Boolean,
    canShowConnectors: Boolean,
    researchOn: Boolean,
    onResearchChange: (Boolean) -> Unit,
    memoryOn: Boolean,
    onMemoryChange: (Boolean) -> Unit,
    onCamera: () -> Unit,
    onDevices: () -> Unit,
    onSkills: () -> Unit,
    onPhotos: () -> Unit,
    onFiles: () -> Unit,
    onAddProject: () -> Unit,
    onPermission: () -> Unit,
    onConnectors: () -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .testTag("add-to-session"),
    ) {
        LedgerLabel(
            stringResource(R.string.add_to_session),
            Modifier.padding(WhelkSpacing.large),
        )
        HairlineDivider()

        actionRow(stringResource(R.string.add_to_session_camera), onCamera)
        actionRow(stringResource(R.string.add_to_session_photos), onPhotos)
        actionRow(stringResource(R.string.add_to_session_files), onFiles)

        if (hasAgentServer) {
            actionRow(stringResource(R.string.add_to_session_project), onAddProject)
            actionRow(stringResource(R.string.add_to_session_permission), onPermission)
        } else {
            disabledRow(
                stringResource(R.string.add_to_session_project),
                stringResource(R.string.add_to_session_add_server_first),
            )
            disabledRow(
                stringResource(R.string.add_to_session_permission),
                stringResource(R.string.add_to_session_add_server_first),
            )
        }
        actionRow(stringResource(R.string.add_to_session_devices), onDevices)

        liveToggleRow(
            stringResource(R.string.add_to_session_research),
            checked = researchOn,
            onCheckedChange = onResearchChange,
        )
        if (canShowConnectors) {
            actionRow(stringResource(R.string.add_to_session_connectors), onConnectors)
        } else {
            disabledRow(stringResource(R.string.add_to_session_connectors))
        }
        if (hasAgentServer) {
            actionRow(stringResource(R.string.add_to_session_skills), onSkills)
        } else {
            disabledRow(
                stringResource(R.string.add_to_session_skills),
                stringResource(R.string.add_to_session_add_server_first),
            )
        }
        if (hasAgentServer) {
            liveToggleRow(
                stringResource(R.string.add_to_session_memory),
                checked = memoryOn,
                onCheckedChange = onMemoryChange,
            )
        } else {
            disabledRow(
                stringResource(R.string.add_to_session_memory),
                stringResource(R.string.add_to_session_add_server_first),
            )
        }

        Row(Modifier.padding(WhelkSpacing.large), horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
            OutlineButton(
                label = stringResource(R.string.conversation_settings_cancel),
                onClick = onCancel,
            )
        }
    }
}

@Composable
private fun actionRow(
    title: String,
    onClick: () -> Unit,
) {
    LedgerRow(selected = false, onClick = onClick) {
        Text(
            text = title,
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
        )
    }
    HairlineDivider()
}

@Composable
private fun disabledRow(
    title: String,
    note: String? = null,
    small: Boolean = false,
) {
    Column(Modifier.fillMaxWidth().padding(WhelkSpacing.large)) {
        Text(
            text = title,
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.secondary,
        )
        Text(
            text = note ?: stringResource(R.string.add_to_session_not_yet),
            style = WhelkTheme.type.ui(if (small) 12 else 13),
            color = WhelkTheme.colors.secondary,
        )
    }
    HairlineDivider()
}

@Composable
private fun liveToggleRow(
    title: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().padding(WhelkSpacing.large),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = title,
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
            modifier = Modifier.weight(1f),
        )
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
    HairlineDivider()
}

@Composable
private fun toggleRow(title: String) {
    Row(
        Modifier.fillMaxWidth().padding(WhelkSpacing.large),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                text = title,
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.secondary,
            )
            Text(
                text = stringResource(R.string.add_to_session_coming_soon),
                style = WhelkTheme.type.ui(12),
                color = WhelkTheme.colors.secondary,
            )
        }
        Switch(checked = false, onCheckedChange = null, enabled = false)
    }
    HairlineDivider()
}
