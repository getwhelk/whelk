package app.whelk.ui.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.core.storage.Conversation
import app.whelk.core.storage.ServerConfig
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerRow
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.isReasoningModel

@Composable
internal fun ConversationSettingsSheet(
    conversation: Conversation?,
    servers: List<ServerConfig>,
    onRefresh: (ServerConfig) -> Unit,
    onSave: (serverId: String?, modelId: String?, reasoningEffort: String?, systemPrompt: String?) -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var serverId by remember(conversation?.id) { mutableStateOf(conversation?.serverId) }
    var modelId by remember(conversation?.id) { mutableStateOf(conversation?.modelId) }
    var effort by remember(conversation?.id) { mutableStateOf(conversation?.reasoningEffort ?: "medium") }
    var prompt by remember(conversation?.id) { mutableStateOf(conversation?.systemPrompt.orEmpty()) }
    val server = servers.firstOrNull { it.id == serverId }
    val modelIsReasoning = modelId?.let { isReasoningModel(it) } ?: false
    val models =
        server
            ?.let { row ->
                val ids = row.cachedModels.map { it.id }.toMutableList()
                row.defaultModel?.let { if (it !in ids) ids.add(0, it) }
                ids
            }.orEmpty()

    Column(
        modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .testTag("conversation-settings"),
    ) {
        LedgerLabel(
            stringResource(R.string.conversation_settings),
            Modifier.padding(WhelkSpacing.large),
        )
        HairlineDivider()

        LedgerLabel(
            stringResource(R.string.conversation_settings_server),
            Modifier.padding(WhelkSpacing.large),
        )
        HairlineDivider()
        LedgerRow(
            selected = serverId == null,
            onClick = {
                serverId = null
                modelId = null
            },
        ) {
            Text(
                text = stringResource(R.string.conversation_settings_automatic),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()
        servers.forEach { row ->
            LedgerRow(
                selected = row.id == serverId,
                onClick = {
                    if (row.id != serverId) modelId = null
                    serverId = row.id
                },
            ) {
                Column {
                    Text(
                        text = row.name,
                        style = WhelkTheme.type.ui(17),
                        color = WhelkTheme.colors.foreground,
                    )
                    Text(
                        text = row.baseUrl,
                        style = WhelkTheme.type.data(12),
                        color = WhelkTheme.colors.secondary,
                    )
                }
            }
            HairlineDivider()
        }

        if (server != null) {
            LedgerLabel(
                stringResource(R.string.conversation_settings_model),
                Modifier.padding(WhelkSpacing.large),
            )
            HairlineDivider()
            LedgerRow(selected = modelId == null, onClick = { modelId = null }) {
                Text(
                    text = stringResource(R.string.conversation_settings_automatic),
                    style = WhelkTheme.type.ui(17),
                    color = WhelkTheme.colors.foreground,
                )
            }
            HairlineDivider()
            models.forEach { id ->
                LedgerRow(selected = id == modelId, onClick = { modelId = id }) {
                    Text(
                        text = id,
                        style = WhelkTheme.type.data(15),
                        color = WhelkTheme.colors.foreground,
                    )
                }
                HairlineDivider()
            }
            Row(Modifier.padding(WhelkSpacing.large)) {
                OutlineButton(
                    label = stringResource(R.string.conversation_settings_refresh),
                    onClick = { onRefresh(server) },
                )
            }
        }

        if (modelIsReasoning) {
            LedgerLabel(
                stringResource(R.string.conversation_settings_effort),
                Modifier.padding(WhelkSpacing.large),
            )
            HairlineDivider()
            listOf(
                "low" to R.string.effort_low,
                "medium" to R.string.effort_medium,
                "high" to R.string.effort_high,
            ).forEach { (value, label) ->
                LedgerRow(selected = value == effort, onClick = { effort = value }) {
                    Text(
                        text = stringResource(label),
                        style = WhelkTheme.type.ui(17),
                        color = WhelkTheme.colors.foreground,
                    )
                }
                HairlineDivider()
            }
        }

        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            LedgerLabel(stringResource(R.string.conversation_settings_prompt))
            LedgerTextField(
                value = prompt,
                onValueChange = { prompt = it },
                placeholder = stringResource(R.string.conversation_settings_prompt_hint),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.small)) {
                OutlineButton(
                    label = stringResource(R.string.conversation_settings_cancel),
                    onClick = onCancel,
                )
                OutlineButton(
                    label = stringResource(R.string.conversation_settings_save),
                    onClick = {
                        onSave(serverId, modelId, if (modelIsReasoning) effort else null, prompt)
                    },
                )
            }
        }
    }
}
