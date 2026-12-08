package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import app.whelk.R
import app.whelk.core.storage.ServerConfig
import app.whelk.seat.JoinOutcome
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import kotlinx.coroutines.launch
import uniffi.whelk_core.SeatInvite

@Composable
fun SeatJoinScreen(
    invite: SeatInvite?,
    whelkServer: ServerConfig?,
    ensureServer: suspend (SeatInvite) -> ServerConfig?,
    onJoin: suspend (ServerConfig, String, String) -> JoinOutcome,
    onDone: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    initialCode: String = "",
) {
    val scope = rememberCoroutineScope()
    var code by remember { mutableStateOf(initialCode.ifEmpty { invite?.code.orEmpty() }) }
    var name by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<Int?>(null) }

    val serverAddress = invite?.url ?: whelkServer?.baseUrl

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState()),
    ) {
        TextLink(
            text = stringResource(R.string.back),
            onClick = onBack,
            modifier = Modifier.padding(WhelkSpacing.large),
        )
        HairlineDivider()

        Column(
            Modifier.padding(WhelkSpacing.large),
            verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
        ) {
            if (invite == null && whelkServer == null) {
                Text(
                    text = stringResource(R.string.join_team_no_server),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                )
                return@Column
            }

            Text(
                text = stringResource(R.string.join_team_intro),
                style = WhelkTheme.type.ui(15),
                color = WhelkTheme.colors.foreground,
            )

            serverAddress?.let { address ->
                LedgerLabel(stringResource(R.string.join_team_server))
                Text(
                    text = address,
                    style = WhelkTheme.type.data(12),
                    color = WhelkTheme.colors.secondary,
                )
            }

            LedgerLabel(stringResource(R.string.join_team_code))
            LedgerTextField(
                value = code,
                onValueChange = {
                    code = it
                    failure = null
                },
                // lint-copy: not-user-facing the invite prefix
                placeholder = "whelk-invite.",
                mono = true,
                keyboardType = KeyboardType.Ascii,
                modifier = Modifier.fillMaxWidth().testTag("invite-code-field"),
            )

            LedgerLabel(stringResource(R.string.join_team_name))
            LedgerTextField(
                value = name,
                onValueChange = {
                    name = it
                    failure = null
                },
                placeholder = "",
                keyboardType = KeyboardType.Text,
                modifier = Modifier.fillMaxWidth().testTag("holder-name-field"),
            )

            failure?.let { message ->
                Text(
                    text = stringResource(message),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.failure,
                    modifier = Modifier.testTag("join-team-error"),
                )
            }

            AccentButton(
                label = stringResource(R.string.join_team_apply),
                enabled = !busy && code.isNotBlank() && name.isNotBlank(),
                modifier = Modifier.testTag("submit-join-button"),
                onClick = {
                    busy = true
                    failure = null
                    scope.launch {
                        val server = invite?.let { ensureServer(it) } ?: whelkServer
                        if (server == null) {
                            busy = false
                            failure = R.string.join_team_failed
                            return@launch
                        }
                        val outcome = onJoin(server, code, name)
                        busy = false
                        when (outcome) {
                            is JoinOutcome.Success -> onDone()
                            is JoinOutcome.Refused -> failure = R.string.join_team_refused
                            is JoinOutcome.Failed -> failure = R.string.join_team_failed
                        }
                    }
                },
            )
        }
    }
}
