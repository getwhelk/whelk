package app.whelk.ui.chat

import androidx.compose.foundation.background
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
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

@Composable
internal fun SkillsScreen(
    state: ChatViewModel.SkillsState,
    enabled: Set<String>,
    onBack: () -> Unit,
    onRetry: () -> Unit,
    onToggle: (String, Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier
            .fillMaxWidth()
            .background(WhelkTheme.colors.background),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = WhelkSpacing.large, vertical = WhelkSpacing.medium),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = stringResource(R.string.add_to_session_skills),
                style = WhelkTheme.type.ui(20),
                color = WhelkTheme.colors.foreground,
            )
            TextLink(text = stringResource(R.string.done), onClick = onBack)
        }
        HairlineDivider()

        when (state) {
            is ChatViewModel.SkillsState.Loading ->
                message(stringResource(R.string.skills_loading))

            is ChatViewModel.SkillsState.NoServer ->
                message(stringResource(R.string.skills_no_server))

            is ChatViewModel.SkillsState.Failed ->
                Column(
                    Modifier.fillMaxWidth().padding(WhelkSpacing.gutter),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(
                        text = stringResource(R.string.skills_failed),
                        style = WhelkTheme.type.ui(17),
                        color = WhelkTheme.colors.foreground,
                    )
                    OutlineButton(
                        label = stringResource(R.string.turn_retry),
                        onClick = onRetry,
                        modifier = Modifier.padding(top = WhelkSpacing.small),
                    )
                }

            is ChatViewModel.SkillsState.Loaded ->
                if (state.skills.isEmpty()) {
                    message(stringResource(R.string.skills_empty))
                } else {
                    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
                        Text(
                            text = stringResource(R.string.skills_intro),
                            style = WhelkTheme.type.ui(13),
                            color = WhelkTheme.colors.secondary,
                            modifier = Modifier.padding(WhelkSpacing.large),
                        )
                        state.skills.forEach { skill ->
                            skillRow(skill, enabled.contains(skill.id), onToggle)
                            HairlineDivider()
                        }
                    }
                }
        }
    }
}

@Composable
private fun message(text: String) {
    Text(
        text = text,
        style = WhelkTheme.type.ui(17),
        color = WhelkTheme.colors.foreground,
        modifier = Modifier.padding(WhelkSpacing.gutter),
    )
}

@Composable
private fun skillRow(
    skill: uniffi.whelk_core.HubSkill,
    checked: Boolean,
    onToggle: (String, Boolean) -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().padding(WhelkSpacing.large),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                text = skill.name,
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
            if (skill.description.isNotEmpty()) {
                Text(
                    text = skill.description,
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.secondary,
                )
            }
        }
        Switch(checked = checked, onCheckedChange = { on -> onToggle(skill.id, on) })
    }
}
