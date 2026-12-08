package app.whelk.ui

import android.content.Intent
import androidx.compose.foundation.background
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.whelk.R
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme

data class SeatInviteMade(
    val code: String,
    val link: String,
)

@Composable
fun InviteSomeoneScreen(
    make: suspend () -> Result<SeatInviteMade>,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    var made by remember { mutableStateOf<SeatInviteMade?>(null) }
    var failed by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        make().onSuccess { made = it }.onFailure { failed = true }
    }

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState())
            .padding(WhelkSpacing.large),
    ) {
        Text(
            stringResource(R.string.invite_title),
            style = WhelkTheme.type.title(20),
            color = WhelkTheme.colors.foreground,
        )
        val shown = made
        when {
            shown != null -> {
                Text(
                    stringResource(R.string.invite_intro),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.padding(top = WhelkSpacing.medium),
                )
                PartnerQr(shown.link, Modifier.padding(top = WhelkSpacing.medium))
                LedgerLabel(stringResource(R.string.join_team_code), Modifier.padding(top = WhelkSpacing.medium))
                Text(
                    shown.code,
                    style = WhelkTheme.type.data(13),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.padding(top = WhelkSpacing.small),
                )
                OutlineButton(
                    label = stringResource(R.string.invite_send_link),
                    onClick = {
                        val send =
                            Intent(Intent.ACTION_SEND)
                                .setType("text/plain")
                                .putExtra(Intent.EXTRA_TEXT, shown.link)
                        context.startActivity(Intent.createChooser(send, null))
                    },
                    modifier = Modifier.fillMaxWidth().padding(top = WhelkSpacing.medium),
                )
            }

            failed ->
                Text(
                    stringResource(R.string.invite_failed),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.failure,
                    modifier = Modifier.padding(top = WhelkSpacing.medium),
                )

            else ->
                Text(
                    stringResource(R.string.invite_making),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.padding(top = WhelkSpacing.medium),
                )
        }
        AccentButton(
            label = stringResource(R.string.done),
            onClick = onBack,
            modifier = Modifier.fillMaxWidth().padding(top = WhelkSpacing.large),
        )
    }
}
